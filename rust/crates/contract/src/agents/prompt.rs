//! O que uma execução, uma correção e uma conferência mandam para a IA.

use super::{Agent, LessonStatus, MAX_ATTEMPTS, RunStatus, schedule::local};
use crate::ai::Provider;

const MAX_KEPT: usize = 20;
const MAX_ERRORS: usize = 3;
const MAX_ANSWER: usize = 4000;
const WEEKDAYS: [&str; 7] =
    ["domingo", "segunda-feira", "terça-feira", "quarta-feira", "quinta-feira", "sexta-feira", "sábado"];
const MONTHS: [&str; 12] = [
    "janeiro",
    "fevereiro",
    "março",
    "abril",
    "maio",
    "junho",
    "julho",
    "agosto",
    "setembro",
    "outubro",
    "novembro",
    "dezembro",
];

/// Uma skill do agent, com o corpo do `SKILL.md`.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct SkillText {
    pub name: String,
    pub body: String,
}

#[derive(Default)]
pub struct PromptContext<'a> {
    /// Vazio: sem projeto.
    pub project_name: &'a str,
    pub skills: &'a [SkillText],
    /// Roda com o VeSTA fechado, sem memória nem biblioteca.
    pub standalone: bool,
}

fn day(ms: i64) -> String {
    local(ms).format("%d/%m/%Y, %H:%M").to_string()
}

/// "quarta-feira, 23 de dezembro de 2026 às 14:30"
fn long_day(ms: i64) -> String {
    use chrono::{Datelike, Timelike};
    let t = local(ms);
    format!(
        "{}, {} de {} de {} às {:02}:{:02}",
        WEEKDAYS[t.weekday().num_days_from_sunday() as usize],
        t.day(),
        MONTHS[t.month0() as usize],
        t.year(),
        t.hour(),
        t.minute()
    )
}

fn list<'a>(items: impl Iterator<Item = &'a str>) -> String {
    items.map(|i| format!("- {i}")).collect::<Vec<_>>().join("\n")
}

fn tail(text: &str) -> &str {
    let skip = text.chars().count().saturating_sub(MAX_ANSWER);
    text.char_indices().nth(skip).map_or("", |(at, _)| &text[at..])
}

fn how_to_work(agent: &Agent, ctx: &PromptContext) -> String {
    let project = ctx.project_name;
    let memory = if ctx.standalone {
        let of = if project.is_empty() { String::new() } else { format!(" do projeto {project}") };
        format!(
            "- Você roda pelo agendador deste computador, com o VeSTA fechado: sem a memória do VeSTA. Trabalhe com a pasta{of} e com as skills abaixo."
        )
    } else {
        let of = if project.is_empty() { "do VeSTA".into() } else { format!("do projeto {project}") };
        let skills = if agent.skills { " e as skills disponíveis" } else { "" };
        format!("- Use a memória {of}{skills} quando ajudarem.")
    };
    let criteria = if agent.criteria.is_empty() {
        "- Esta tarefa ainda não diz quando está pronta. Proponha de 2 a 5 critérios, cada um numa linha \"Critério sugerido: …\": o que a pessoa vê quando dá certo, algo que dá para conferir. Valem com o sim dela.\n"
    } else {
        ""
    };
    format!(
        "## Como trabalhar\n{memory}\n\
         - Não publique nada fora deste computador (push, PR, comentários, mensagens, e-mails): prepare e descreva para a pessoa aprovar.\n\
         - Se travar ou precisar de uma decisão, pare e diga exatamente o que precisa.\n\
         - Termine com uma linha \"Resumo: …\" de uma frase: o que fez, o que achou ou o que precisa da pessoa.\n\
         - Depois, uma linha \"Veredito: ok\", \"Veredito: parcial\", \"Veredito: falhou\" ou \"Veredito: precisa de você\". ok só quando tudo o que a tarefa pede funciona de fato e você conferiu o resultado como a pessoa vai vê-lo; o que você não conseguiu conferir torna o veredito parcial. Testes passando não bastam se o resultado em si tem problema.\n\
         - Se aprendeu algo que deve valer nas próximas vezes (um atalho, uma armadilha, uma preferência da pessoa), escreva também uma linha \"Lição: …\" por aprendizado, no máximo duas. Se a pessoa corrigir você nesta conversa, faça o mesmo. A lição de um problema que você resolveu vale já; as outras a pessoa aprova antes.\n\
         {criteria}- Se a tarefa abaixo estiver ambígua ou desatualizada, proponha uma versão melhor numa linha \"Pedido sugerido: …\". Ela só vale com o sim da pessoa."
    )
}

/// Quem o agent é, como trabalhar sozinho, o que aprendeu, os problemas recentes, o último resultado, as skills dele
/// e por fim a tarefa.
pub fn build_prompt(agent: &Agent, now: i64, ctx: &PromptContext) -> String {
    let mut parts = vec![
        format!(
            "Você é o agent \"{}\" do VeSTA, rodando sozinho ({}): ninguém está acompanhando agora.",
            agent.name,
            long_day(now)
        ),
        how_to_work(agent, ctx),
    ];
    if !agent.criteria.is_empty() {
        let after = if agent.check { " Depois de você, outra IA confere estes itens." } else { "" };
        parts.push(format!(
            "## Pronto quando\n{}\nConfira cada item como a pessoa vai ver e diga, item por item, se passou. Veredito ok só com todos passando.{after}",
            list(agent.criteria.iter().map(String::as_str))
        ));
    }
    let kept: Vec<&str> =
        agent.lessons_with(LessonStatus::Kept).take(MAX_KEPT).map(|l| l.text.as_str()).collect();
    if !kept.is_empty() {
        parts.push(format!("## O que você já aprendeu\n{}", list(kept.into_iter())));
    }
    // Só os problemas desde a última que deu certo, para o agent não repetir o caminho.
    let errors: Vec<String> = agent
        .runs
        .iter()
        .take_while(|r| r.status != RunStatus::Ok)
        .filter(|r| r.status == RunStatus::Error)
        .take(MAX_ERRORS)
        .map(|r| {
            let what = [&r.error, &r.summary].into_iter().find(|t| !t.is_empty());
            format!("{}: {}", day(r.at), what.map_or("sem detalhe", String::as_str))
        })
        .collect();
    if !errors.is_empty() {
        parts.push(format!(
            "## Execuções com problema desde a última que deu certo\n{}\nResolva o que ficou pendente antes de dar ok e não repita o mesmo caminho. Se o problema não depende de você, diga exatamente o que a pessoa precisa fazer.",
            list(errors.iter().map(String::as_str))
        ));
    }
    let last = agent.runs.iter().find(|r| r.status == RunStatus::Ok && !r.summary.is_empty());
    if let Some(last) = last {
        parts.push(format!("## Última execução que deu certo\n{}", last.summary));
    }
    if !ctx.skills.is_empty() {
        let skills: Vec<String> =
            ctx.skills.iter().map(|k| format!("<skill nome=\"{}\">\n{}\n</skill>", k.name, k.body)).collect();
        parts.push(format!(
            "## Skills deste agent\nSiga estas skills, escolhidas pela pessoa para este trabalho.\n\n{}",
            skills.join("\n\n")
        ));
    }
    parts.push(format!("## Tarefa\n{}", agent.prompt));
    parts.join("\n\n")
}

/// O turno seguinte do ciclo de correção. `check`: quem reprovou foi a conferência.
pub fn retry_prompt(reason: &str, attempt: u32, check: bool) -> String {
    let who = if check {
        "Uma conferência independente, feita por outra IA, não aprovou o resultado: "
    } else {
        "Seu veredito não foi ok: "
    };
    let reason = reason.trim_end_matches(|c: char| c == '.' || c.is_whitespace());
    let reason = if reason.is_empty() { "sem detalhe" } else { reason };
    format!(
        "{who}{reason}.\nEsta é a tentativa {attempt} de {MAX_ATTEMPTS} desta execução. Corrija o que faltou, por outro caminho se o anterior não deu, e confira de novo o resultado como a pessoa vai vê-lo.\nTermine de novo com \"Resumo: …\" e \"Veredito: …\". Se o que destravou valer para as próximas vezes, escreva também \"Lição: …\". Se não depende de você, use \"Veredito: precisa de você\" e diga exatamente o que a pessoa deve fazer."
    )
}

/// O executor não tem um chat: a chamada seguinte leva o primeiro pedido, a última resposta e a correção.
pub fn follow_up_prompt(base: &str, last: &str, retry: &str) -> String {
    format!("{base}\n\n## Sua resposta na tentativa anterior\n{}\n\n## Agora\n{retry}", tail(last))
}

/// `copy`: a conferência roda numa cópia descartável com acesso total; sem cópia ela só lê.
pub fn check_prompt(agent: &Agent, answer: &str, project_name: &str, copy: bool) -> String {
    let project =
        if project_name.is_empty() { String::new() } else { format!(", no projeto {project_name}") };
    let how = if copy {
        " Você está numa cópia descartável do projeto, com acesso total: rode, instale, suba o app e abra o que a pessoa abriria. Nada do que mudar aqui volta para a pessoa, então não conserte o trabalho: só confira."
    } else {
        " Sem alterar nada: leia arquivos, rode só comandos que não mudam nada, abra o que a pessoa abriria."
    };
    [
        format!(
            "Você confere o trabalho do agent \"{}\" do VeSTA{project}. Ele diz que terminou. Não confie no relato: confira você mesmo.{how}",
            agent.name
        ),
        format!("## Tarefa do agent\n{}", agent.prompt),
        format!("## Pronto quando\n{}", list(agent.criteria.iter().map(String::as_str))),
        format!("## O que o agent respondeu\n{}", tail(answer)),
        "## Como responder\nPara cada item de \"Pronto quando\", diga em uma linha se passou e como conferiu. Termine com uma destas linhas:\n\
         - \"Conferência: ok\", só se todos passaram.\n\
         - \"Conferência: falhou: <o que não passou, em uma frase>\".\n\
         - \"Conferência: não deu: <por quê>\", quando não foi possível conferir (sem acesso, sem a ferramenta)."
            .into(),
    ]
    .join("\n\n")
}

/// A conferência usa um modelo mais leve quando o agent roda nos mais pesados do Claude.
pub fn check_model(agent: &Agent) -> String {
    let heavy =
        agent.model.is_empty() || ["opus", "fable"].iter().any(|m| agent.model.to_lowercase().contains(m));
    if agent.provider == Provider::Claude && heavy { "claude-sonnet-5-5".into() } else { agent.model.clone() }
}
