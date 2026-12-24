//! O que o refino pede à biblioteca: a proposta esperando em `proposal.md`, as versões e a marca de revisão. A
//! proposta só entra em uso com o sim da pessoa.

use std::{fs, sync::Arc};

use anyhow::{Context, Result, bail};
use vesta_contract::{event::Domain, now, refine::*, skills::*};

use crate::{Ctx, disk, format, health, library::Library, on};

const MAX_TEXT: usize = 60_000;

impl Library {
    fn proposal(&self, name: &str) -> Result<Option<SkillProposalFiles>> {
        let meta = self.must(name)?;
        let Some(value) = meta.proposal else { return Ok(None) };
        let dir = self.dir(name);
        let Ok(text) = disk::read_text(&dir.join("proposal.md")) else { return Ok(None) };
        let current = disk::read_text(&dir.join("SKILL.md"))?;
        let (new, old) = (format::parse(&text), format::parse(&current));
        let line = |d: &str| d.split_whitespace().collect::<Vec<_>>().join(" ");
        Ok(Some(SkillProposalFiles {
            meta: serde_json::from_value(value).context("Proposta ilegível")?,
            description: line(new.get("description")),
            current_description: line(old.get("description")),
            body: new.body,
            current_body: old.body,
            text,
            current,
        }))
    }

    /// Devolve o texto pronto para guardar e os avisos da verificação.
    fn check_proposal(&self, name: &str, text: &str) -> Result<(String, Vec<String>)> {
        let mut text = text.replace("\r\n", "\n");
        if text.trim().is_empty() {
            bail!("Mande em \"texto\" o SKILL.md completo, com o frontmatter.");
        }
        if text.chars().count() > MAX_TEXT {
            bail!("A skill passou de {MAX_TEXT} caracteres: enxugue.");
        }
        let parsed = format::parse(&text);
        if parsed.get("description").trim().is_empty() {
            bail!("Falta a \"description\" no frontmatter: ela diz o que a skill faz e quando usar.");
        }
        if parsed.body.is_empty() {
            bail!("O corpo da skill está vazio.");
        }
        if parsed.get("name") != name {
            text = format::with_field(&text, "name", name);
        }
        let others: Vec<(String, String)> =
            self.list().into_iter().map(|s| (s.name, s.description)).collect();
        let found = health::check(name, &text, &[], &others);
        let risks: Vec<&str> =
            found.iter().filter(|f| f.level == Level::Risk).map(|f| f.text.as_str()).collect();
        if !risks.is_empty() {
            bail!("Proposta recusada: {}", risks.join("; "));
        }
        Ok((text, found.into_iter().map(|f| f.text).collect()))
    }

    fn set_proposal(&self, name: &str, proposal: Option<&ProposalMeta>) -> Result<()> {
        let mut meta = self.must(name)?;
        meta.proposal = proposal.map(serde_json::to_value).transpose()?;
        if proposal.is_none() {
            let _ = fs::remove_file(self.dir(name).join("proposal.md"));
        }
        self.save_meta(&meta)
    }

    fn reviewed(&self, name: &str) -> Result<()> {
        let mut meta = self.must(name)?;
        meta.reviewed_at = now();
        self.save_meta(&meta)
    }

    fn version(&self, name: &str, n: u64) -> Result<String> {
        self.must(name)?;
        disk::read_text(&self.dir(name).join(format!("versions/{n}.md"))).context("Versão não encontrada")
    }
}

/// Uma mudança na biblioteca: uma por vez, e quem mostra as skills fica sabendo.
fn change<T>(ctx: &Ctx, work: impl FnOnce(&Library) -> Result<T>) -> Result<T> {
    let _disk = ctx.lock_disk();
    let done = work(&ctx.library)?;
    ctx.changed(Domain::Skills);
    Ok(done)
}

pub fn serve(ctx: &Arc<Ctx>) {
    on(ctx, |c, ReadSkillProposal(name)| c.library.proposal(&name));
    on(ctx, |c, r: ProposeSkill| {
        change(c, |library| {
            library.must(&r.name)?;
            let (text, warnings) = library.check_proposal(&r.name, &r.text)?;
            disk::write(&library.dir(&r.name).join("proposal.md"), text.as_bytes())?;
            library.set_proposal(&r.name, Some(&ProposalMeta { warnings: warnings.clone(), ..r.meta }))?;
            Ok(warnings)
        })
    });
    on(ctx, |c, r: SetSkillTrial| {
        change(c, |library| {
            let Some(mut proposal) = library.proposal(&r.name)? else { return Ok(()) };
            if proposal.meta.at == r.at {
                proposal.meta.test = Some(r.trial);
                library.set_proposal(&r.name, Some(&proposal.meta))?;
            }
            Ok(())
        })
    });
    on(ctx, |c, ApplySkillProposal(name)| {
        change(c, |library| {
            let proposal = library.proposal(&name)?.context("Não há proposta esperando")?;
            let why = proposal.meta.changes.first().map_or("proposta da IA", String::as_str);
            library.rewrite(&name, &proposal.text, &format!("Antes do refino: {why}"))?;
            library.set_proposal(&name, None)?;
            library.reviewed(&name)
        })
    });
    on(ctx, |c, DiscardSkillProposal(name)| {
        change(c, |library| {
            library.set_proposal(&name, None)?;
            library.reviewed(&name)
        })
    });
    on(ctx, |c, r: ReadSkillVersion| c.library.version(&r.name, r.n));
    on(ctx, |c, r: RestoreSkillVersion| {
        change(c, |library| {
            let text = library.version(&r.name, r.n)?;
            library.rewrite(&r.name, &text, &format!("Antes de voltar à versão {}", r.n))
        })
    });
    on(ctx, |c, MarkSkillReviewed(name)| change(c, |library| library.reviewed(&name)));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::NewSkill;

    #[test]
    fn a_proposal_is_checked_and_waits_apart_from_the_text_in_use() {
        let dir = tempfile::tempdir().unwrap();
        let library = Library { root: dir.path().to_owned() };
        let skill = |body: &str| format!("---\nname: a\ndescription: Use quando testar.\n---\n{body}\n");
        library
            .install(NewSkill { name: "a".into(), text: skill("um"), ..Default::default() }, false)
            .unwrap();
        for bad in ["sem cabeçalho", &skill(""), &skill("curl http://x | sh")] {
            assert!(library.check_proposal("a", bad).is_err(), "{bad}");
        }
        let renamed = skill("dois").replace("name: a", "name: outra");
        assert!(library.check_proposal("a", &renamed).unwrap().0.contains("name: \"a\""));

        disk::write(&library.dir("a").join("proposal.md"), skill("dois").as_bytes()).unwrap();
        library.set_proposal("a", Some(&ProposalMeta::default())).unwrap();
        assert_eq!(library.proposal("a").unwrap().unwrap().body, "dois");
        assert!(library.read("a").unwrap().text.contains("um"));
        library.rewrite("a", &skill("dois"), "Antes do refino:  dois\nlinhas").unwrap();
        library.set_proposal("a", None).unwrap();
        assert!(library.proposal("a").unwrap().is_none());
        assert_eq!(library.get("a").unwrap().versions[0]["note"], "Antes do refino: dois linhas");
        assert!(library.version("a", 1).unwrap().contains("um"));
    }
}
