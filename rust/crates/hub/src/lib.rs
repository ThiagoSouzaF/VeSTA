//! O hub: a peça central do VeSTA.
//!
//! Os serviços se registram nele e as telas falam só com ele. Um pedido ([`Request`]) vai para o único serviço que o
//! atende; um [`Event`] vai para todos que escutam. O hub também é dono do ciclo de vida: cada serviço diz como parar e
//! [`Hub::stop`] encerra todos, na ordem inversa em que subiram.

use std::{
    any::{Any, TypeId, type_name},
    collections::HashMap,
    future::Future,
    sync::{Arc, Mutex, RwLock},
};

use anyhow::{Result, anyhow, bail};
use futures::future::{BoxFuture, FutureExt};
use tokio::{runtime::Handle, sync::mpsc};
use vesta_contract::{Event, Request};

type Message = Box<dyn Any + Send>;
type Route = Arc<dyn Fn(Message) -> BoxFuture<'static, Result<Message>> + Send + Sync>;
type Stop = Box<dyn FnOnce() -> BoxFuture<'static, ()> + Send>;

pub type Events = mpsc::UnboundedReceiver<Event>;

#[derive(Clone)]
pub struct Hub(Arc<Inner>);

struct Inner {
    runtime: Handle,
    routes: RwLock<HashMap<TypeId, Route>>,
    listeners: Mutex<Vec<mpsc::UnboundedSender<Event>>>,
    stops: Mutex<Vec<Stop>>,
}

impl Hub {
    pub fn new(runtime: Handle) -> Self {
        Self(Arc::new(Inner {
            runtime,
            routes: RwLock::default(),
            listeners: Mutex::default(),
            stops: Mutex::default(),
        }))
    }

    /// Registra quem atende o pedido `R`. Dois serviços para o mesmo pedido é erro de programação.
    pub fn serve<R, F, Fut>(&self, handler: F)
    where
        R: Request,
        F: Fn(R) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<R::Reply>> + Send + 'static,
    {
        let route: Route = Arc::new(move |message| {
            let request = message.downcast::<R>().expect("o hub roteia pelo tipo do pedido");
            let reply = handler(*request);
            async move { reply.await.map(|r| Box::new(r) as Message) }.boxed()
        });
        let old = self.0.routes.write().unwrap().insert(TypeId::of::<R>(), route);
        assert!(old.is_none(), "dois serviços atendem {}", type_name::<R>());
    }

    /// Faz um pedido e espera a resposta. Pode ser chamado de qualquer thread ou executor: o serviço roda no runtime do
    /// hub, e um pânico dele vira um erro para quem pediu em vez de derrubar o app.
    pub fn ask<R: Request>(&self, request: R) -> impl Future<Output = Result<R::Reply>> + Send + use<R> {
        let route = self.0.routes.read().unwrap().get(&TypeId::of::<R>()).cloned();
        let task = route.map(|route| self.0.runtime.spawn(async move { route(Box::new(request)).await }));
        async move {
            let Some(task) = task else { bail!("Nenhum serviço atende {}", type_name::<R>()) };
            let reply = task.await.map_err(|e| anyhow!("O serviço falhou: {e}"))??;
            Ok(*reply.downcast::<R::Reply>().expect("a resposta tem o tipo do pedido"))
        }
    }

    pub fn emit(&self, event: Event) {
        self.0.listeners.lock().unwrap().retain(|listener| listener.send(event.clone()).is_ok());
    }

    pub fn listen(&self) -> Events {
        let (sender, receiver) = mpsc::unbounded_channel();
        self.0.listeners.lock().unwrap().push(sender);
        receiver
    }

    /// Roda uma tarefa de fundo de um serviço.
    pub fn spawn<F>(&self, task: F) -> tokio::task::JoinHandle<F::Output>
    where
        F: Future + Send + 'static,
        F::Output: Send + 'static,
    {
        self.0.runtime.spawn(task)
    }

    /// O que o serviço precisa fazer antes de o app fechar.
    pub fn on_stop<F, Fut>(&self, stop: F)
    where
        F: FnOnce() -> Fut + Send + 'static,
        Fut: Future<Output = ()> + Send + 'static,
    {
        self.0.stops.lock().unwrap().push(Box::new(move || stop().boxed()));
    }

    pub async fn stop(&self) {
        let stops = std::mem::take(&mut *self.0.stops.lock().unwrap());
        for stop in stops.into_iter().rev() {
            stop().await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vesta_contract::event::Domain;

    struct Double(i32);
    struct Boom;
    vesta_contract::request! { Double => i32; Boom => (); }

    fn hub() -> Hub {
        Hub::new(Handle::current())
    }

    #[tokio::test]
    async fn a_request_reaches_its_service() {
        let hub = hub();
        hub.serve(|Double(n)| async move { Ok(n * 2) });
        assert_eq!(hub.ask(Double(21)).await.unwrap(), 42);
    }

    #[tokio::test]
    async fn an_unserved_or_broken_request_is_an_error_not_a_crash() {
        let hub = hub();
        assert!(hub.ask(Double(1)).await.unwrap_err().to_string().contains("Nenhum serviço"));
        hub.serve(|_: Boom| async { panic!("quebrou") });
        assert!(hub.ask(Boom).await.unwrap_err().to_string().contains("falhou"));
    }

    #[tokio::test]
    async fn events_reach_every_listener_and_services_stop_in_reverse() {
        let hub = hub();
        let (mut a, mut b) = (hub.listen(), hub.listen());
        hub.emit(Event::Changed(Domain::Projects));
        assert!(matches!(a.recv().await, Some(Event::Changed(Domain::Projects))));
        assert!(b.recv().await.is_some());

        let order = Arc::new(Mutex::new(Vec::new()));
        for name in ["primeiro", "segundo"] {
            let order = order.clone();
            hub.on_stop(move || async move { order.lock().unwrap().push(name) });
        }
        hub.stop().await;
        assert_eq!(*order.lock().unwrap(), ["segundo", "primeiro"]);
    }
}
