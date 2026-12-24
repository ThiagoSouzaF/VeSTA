//! Para onde ir. Uma tela não conhece a outra: ela diz [`go`] e a casca abre.

use gpui_kit::*;
use vesta_contract::{refine::Target, tools::Screen};

const LIMIT: usize = 50;

#[derive(Clone, Debug, PartialEq)]
pub enum Route {
    Home,
    /// Um chat existente, ou um novo no projeto dado (`None`: Espaço pessoal).
    Chat {
        chat: Option<String>,
        project: Option<String>,
    },
    Activity,
    Agents,
    /// A lista de quests, ou o detalhe da quest dada.
    Quests(Option<String>),
    /// A lista de equipes, ou a equipe dada.
    Teams(Option<String>),
    /// Onde os agents rodam com o VeSTA fechado.
    Places,
    Memory,
    Skills,
    /// O refino de uma skill ou de um agent.
    Refine(Target),
    /// O que pede refino e a revisão automática.
    RefineAuto,
    Usage,
    Connections,
    Settings,
}

/// O caminho percorrido, como o de um navegador.
pub struct Nav {
    stack: Vec<Route>,
    index: usize,
}

struct Shared(Entity<Nav>);
impl Global for Shared {}

pub fn init(cx: &mut App) {
    let nav = cx.new(|_| Nav { stack: vec![Route::Home], index: 0 });
    cx.set_global(Shared(nav));
}

pub fn shared(cx: &App) -> Entity<Nav> {
    cx.global::<Shared>().0.clone()
}

pub fn go(route: Route, cx: &mut App) {
    change(cx, |nav| nav.push(route));
}
/// Troca o lugar atual sem criar um passo (um chat novo que ganhou nome, um que foi apagado).
pub fn replace(route: Route, cx: &mut App) {
    change(cx, |nav| nav.stack[nav.index] = route);
}
/// A tela que uma conversa pediu para abrir.
pub fn open_asked(screen: Screen, cx: &mut App) {
    match screen {
        Screen::Settings(_) => go(Route::Settings, cx),
        Screen::Quest(id) => go(Route::Quests(Some(id)), cx),
    }
}
pub fn back(cx: &mut App) {
    change(cx, |nav| nav.index = nav.index.saturating_sub(1));
}
pub fn forward(cx: &mut App) {
    change(cx, |nav| nav.index = (nav.index + 1).min(nav.stack.len() - 1));
}

fn change(cx: &mut App, change: impl FnOnce(&mut Nav)) {
    shared(cx).update(cx, |nav, cx| {
        let before = nav.here().clone();
        change(nav);
        if *nav.here() != before {
            cx.notify();
        }
    });
}

impl Nav {
    pub fn here(&self) -> &Route {
        &self.stack[self.index]
    }
    pub fn can_back(&self) -> bool {
        self.index > 0
    }
    pub fn can_forward(&self) -> bool {
        self.index + 1 < self.stack.len()
    }
    fn push(&mut self, route: Route) {
        if *self.here() == route {
            return;
        }
        self.stack.truncate(self.index + 1);
        self.stack.push(route);
        if self.stack.len() > LIMIT {
            self.stack.remove(0);
        }
        self.index = self.stack.len() - 1;
    }
}

#[cfg(test)]
mod tests {
    use super::{Nav, Route};

    #[test]
    fn a_new_step_drops_what_was_ahead() {
        let mut nav = Nav { stack: vec![Route::Home], index: 0 };
        nav.push(Route::Usage);
        nav.push(Route::Usage);
        nav.push(Route::Settings);
        assert_eq!(nav.stack.len(), 3);
        nav.index = 1;
        nav.push(Route::Connections);
        assert_eq!(nav.stack, [Route::Home, Route::Usage, Route::Connections]);
        assert!(nav.can_back() && !nav.can_forward());
    }
}
