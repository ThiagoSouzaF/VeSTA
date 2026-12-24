//! A instrução que diz à IA qual é o escopo dela na memória compartilhada.

use vesta_contract::ai::Mode;

use crate::mcp::MEMORY_SERVER;

const PROFILE_CATEGORIES: &str = "stack, architecture, workflow, testing, tools, style, habits";

/// Sem `workspace`/`project` as ferramentas gravam no padrão do servidor. Em consulta nunca pede para gravar.
/// `handoff`: a conversa veio de outra IA.
pub fn memory_hint(project_id: Option<&str>, mode: Mode, handoff: bool) -> String {
    let project = project_id.filter(|p| !p.is_empty()).unwrap_or("inbox");
    let mut lines = vec![
        format!(
            "Você tem acesso à memória compartilhada do VeSTA pelas ferramentas MCP do servidor \"{MEMORY_SERVER}\" (AI Memory). Nelas, passe workspace \"vesta\" e project \"{project}\" (exceto nas gravações com scope \"profile\", que valem para todos os projetos e não levam workspace/project)."
        ),
        format!(
            "O perfil do usuário e o resumo do projeto já vêm junto desta mensagem, quando existem: use memory_query só quando precisar de algo específico que não esteja ali. Antes de delegar a um subagente, consulte a memória você mesmo e repasse no prompt dele o contexto relevante: subagentes com lista de ferramentas própria podem não ter acesso à memória. Se o subagente tiver acesso, mande-o usar workspace \"vesta\" e project \"{project}\"."
        ),
    ];
    if handoff {
        lines.push(format!(
            "Esta conversa veio de outra IA: se houver uma passagem de contexto pendente que você não viu, use memory_handoff_accept (workspace \"vesta\", project \"{project}\")."
        ));
    }
    if mode == Mode::Read {
        lines.push("Modo consulta: apenas consulte a memória. Não grave nada, nem preferências; se algo merecer registro, diga ao usuário.".into());
    } else {
        lines.push("Use memory_write_page para registrar decisões, fatos e lições duráveis deste projeto (caminhos como \"agentes/<assunto>.md\"); tags e entities são listas (arrays), por exemplo tags: [\"decisao\"], entities: [\"VeSTA\"]. Não grave segredos nem trechos longos de código.".into());
        lines.push(format!(
            "Quando o usuário expressar uma preferência durável (como gosta de trabalhar, stack, estilo, ferramentas, idioma), grave-a no perfil: memory_write_page com scope \"profile\" e path \"<categoria>/<assunto>.md\" (categorias: {PROFILE_CATEGORIES}; sem o prefixo profile/), uma preferência por página, o corpo começando com \"# Título\" e a frase da preferência na linha seguinte. Antes, consulte (memory_query) se o assunto já existe: se existir, atualize a mesma página (expected_page_id da leitura) em vez de duplicar; para uma nova, use create_only true. Só preferências que o usuário disse de fato, nunca suposições. O perfil vale para todos os projetos: decisões, regras e fatos de um projeto (banco, engine, cursos, deploy, um jogo) vão no projeto, nunca no perfil."
        ));
    }
    lines.join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_read_only_chat_is_never_asked_to_write() {
        let read = memory_hint(None, Mode::Read, false);
        assert!(read.contains("project \"inbox\"") && !read.contains("memory_write_page"));
        let edit = memory_hint(Some("p1"), Mode::Edit, true);
        assert!(
            edit.contains("memory_write_page")
                && edit.contains("memory_handoff_accept")
                && edit.contains("\"p1\"")
        );
    }
}
