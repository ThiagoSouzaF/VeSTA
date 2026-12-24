//! O aviso de que a conversa pertence a outra tela (uma quest, um agent, uma equipe), com o caminho até lá.

use gpui_kit::*;
use vesta_contract::{chat::ChatHead, refine::Target};

use crate::{
    kit::button,
    nav::{Route, go},
    theme::ActiveInk,
};

struct Owner {
    says: &'static str,
    open: &'static str,
    route: Route,
}

fn of(head: &ChatHead) -> Option<Owner> {
    let id = |key: &str| head.extra.get(key).and_then(|v| v.as_str()).map(str::to_owned);
    let refine = head.extra.get("refine").and_then(|v| serde_json::from_value::<Target>(v.clone()).ok());
    if let Some(target) = refine {
        let says = match target {
            Target::Skill { .. } => "Esta conversa refina uma skill. Nada muda sem o seu sim.",
            Target::Agent { .. } => "Esta conversa refina um agent. Nada muda sem o seu sim.",
        };
        return Some(Owner { says, open: "Ver a proposta", route: Route::Refine(target) });
    }
    if let Some(quest) = id("questId") {
        let lead = id("questRole").as_deref() == Some("lead");
        let says =
            if lead { "Esta conversa conduz uma quest." } else { "Esta conversa é uma etapa de uma quest." };
        return Some(Owner { says, open: "Abrir a quest", route: Route::Quests(Some(quest)) });
    }
    if let Some(team) = id("teamId") {
        let says = "Esta conversa é de um membro de uma equipe.";
        return Some(Owner { says, open: "Abrir a equipe", route: Route::Teams(Some(team)) });
    }
    id("agentId").map(|_| Owner {
        says: "Esta conversa é de um agent.",
        open: "Abrir os agents",
        route: Route::Agents,
    })
}

pub fn bar(head: &ChatHead, cx: &App) -> Option<impl IntoElement> {
    let Owner { says, open, route } = of(head)?;
    let ink = cx.ink();
    let line = div()
        .flex()
        .items_center()
        .gap_3()
        .px_5()
        .py_2()
        .border_b_1()
        .border_color(ink.border)
        .bg(ink.panel)
        .child(div().flex_1().min_w_0().truncate().text_color(ink.text).child(says))
        .child(button("owner", open, false, cx).on_click(move |_, _, cx| go(route.clone(), cx)));
    Some(line)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{ChatHead, Route, of};

    #[test]
    fn a_chat_points_to_the_screen_it_belongs_to() {
        let route = |key: &str| {
            let mut head = ChatHead::default();
            head.extra.insert(key.into(), json!("x"));
            of(&head).map(|o| o.route)
        };
        assert_eq!(route("questId"), Some(Route::Quests(Some("x".into()))));
        assert_eq!(route("teamId"), Some(Route::Teams(Some("x".into()))));
        assert_eq!(route("agentId"), Some(Route::Agents));
        assert_eq!(route("outro"), None);
    }
}
