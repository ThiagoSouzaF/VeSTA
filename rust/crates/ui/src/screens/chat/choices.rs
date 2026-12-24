//! As escolhas embaixo da mensagem: a IA, o modelo, o esforço e o acesso.

use gpui_kit::{
    component::{
        button::{Button, ButtonVariants},
        menu::{DropdownMenu, PopupMenuItem},
    },
    *,
};
use vesta_contract::{
    ai::{Effort, Mode, Provider},
    chat::UpdateChat,
};

use super::composer::Composer;

impl Composer {
    fn models(&self) -> Vec<String> {
        let current = self.connections.iter().find(|c| c.provider == self.chat.provider);
        current.map(|c| c.models.clone()).unwrap_or_default()
    }

    pub(super) fn provider_menu(&self, cx: &Context<Self>) -> impl IntoElement {
        let this = cx.entity();
        let current = self.chat.provider;
        let options: Vec<_> = Provider::ALL
            .into_iter()
            .map(|p| (p, self.connections.iter().any(|c| c.provider == p && c.exe.is_some())))
            .collect();
        picker("provider", current.name()).dropdown_menu(move |menu, _, _| {
            options.iter().fold(menu, |menu, &(provider, installed)| {
                let this = this.clone();
                menu.item(
                    PopupMenuItem::new(provider.name())
                        .checked(provider == current)
                        .disabled(!installed)
                        .on_click(move |_, _, cx| {
                            this.update(cx, |this, cx| this.set_provider(provider, cx))
                        }),
                )
            })
        })
    }

    pub(super) fn model_menu(&self, cx: &Context<Self>) -> impl IntoElement {
        let this = cx.entity();
        let current = self.chat.model.clone();
        let label = if current.is_empty() { "Padrão da conta".into() } else { current.clone() };
        let models: Vec<String> = std::iter::once(String::new()).chain(self.models()).collect();
        picker("model", label).dropdown_menu(move |menu, _, _| {
            models.iter().fold(menu.scrollable(true).max_h(px(360.)), |menu, model| {
                let (this, model) = (this.clone(), model.clone());
                let name = if model.is_empty() { "Padrão da conta".into() } else { model.clone() };
                menu.item(PopupMenuItem::new(name).checked(model == current).on_click(move |_, _, cx| {
                    let change = UpdateChat { model: Some(model.clone()), ..Default::default() };
                    this.update(cx, |this, cx| this.update(change, cx));
                }))
            })
        })
    }

    pub(super) fn effort_menu(&self, cx: &Context<Self>) -> impl IntoElement {
        let this = cx.entity();
        let current = self.chat.effort;
        let name = |e: Option<Effort>| match e {
            None => "Esforço padrão",
            Some(Effort::Low) => "Esforço baixo",
            Some(Effort::Medium) => "Esforço médio",
            Some(Effort::High) => "Esforço alto",
            Some(Effort::Xhigh) => "Esforço muito alto",
            Some(Effort::Max) => "Esforço máximo",
        };
        picker("effort", name(current)).dropdown_menu(move |menu, _, _| {
            let options = std::iter::once(None).chain(Effort::ALL.map(Some));
            options.fold(menu, |menu, effort| {
                let this = this.clone();
                menu.item(PopupMenuItem::new(name(effort)).checked(effort == current).on_click(
                    move |_, _, cx| {
                        let change = UpdateChat { effort: Some(effort), ..Default::default() };
                        this.update(cx, |this, cx| this.update(change, cx));
                    },
                ))
            })
        })
    }

    pub(super) fn mode_menu(&self, cx: &Context<Self>) -> impl IntoElement {
        let this = cx.entity();
        let (current, provider) = (self.chat.mode, self.chat.provider);
        picker("mode", current.name()).dropdown_menu(move |menu, _, _| {
            Mode::ALL.into_iter().fold(menu, |menu, mode| {
                let this = this.clone();
                menu.item(
                    PopupMenuItem::new(mode.name())
                        .checked(mode == current)
                        .disabled(mode == Mode::Ask && provider == Provider::Drael)
                        .on_click(move |_, _, cx| {
                            let change = UpdateChat { mode: Some(mode), ..Default::default() };
                            this.update(cx, |this, cx| this.update(change, cx));
                        }),
                )
            })
        })
    }
}

fn picker(id: &'static str, label: impl Into<SharedString>) -> Button {
    Button::new(id).ghost().label(label).dropdown_caret(true).compact()
}
