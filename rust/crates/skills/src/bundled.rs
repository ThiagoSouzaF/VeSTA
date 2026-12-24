//! As skills que vêm com o VeSTA (`<embutidos>/skills/<nome>`). Cada uma entra na biblioteca uma vez: a removida não
//! volta, a da pessoa com o mesmo nome fica, e uma versão nova só troca uma cópia que ela não editou.

use std::{collections::BTreeMap, path::Path};

use anyhow::Result;
use vesta_contract::skills::Source;
use vesta_store::Store;

use crate::{
    disk, format,
    library::{Library, NewSkill},
};

const LABEL: &str = "Vem com o VeSTA";
const RECORD: &str = "bundledSkills";

pub fn seed(library: &Library, store: &Store, dir: &Path) -> Result<Vec<String>> {
    let mut given: BTreeMap<String, i64> = store.record(RECORD)?.unwrap_or_default();
    let mut done = Vec::new();
    for skill in disk::subdirs(dir) {
        let name = disk::file_name(&skill);
        let Ok(text) = disk::read_text(&skill.join("SKILL.md")) else { continue };
        let version = format::parse(&text).get("version").parse().unwrap_or(1);
        let had = given.get(&name).copied();
        let current = library.get(&name);
        if had.is_some_and(|had| version <= had) {
            continue;
        }
        given.insert(name.clone(), version);
        let edited = || {
            !current.as_ref().is_some_and(|c| c.source.kind == "vesta")
                || library.read(&name).map_or(true, |d| d.original.as_ref() != Some(&d.text))
        };
        // Já havia uma da pessoa com este nome, ou ela removeu ou editou a nossa: nada é forçado.
        if (had.is_none() && current.is_some()) || (had.is_some() && edited()) {
            continue;
        }
        let files = disk::walk(&skill.join("files"))
            .into_iter()
            .map(|p| Ok((p.clone(), disk::read_text(&skill.join("files").join(&p))?)))
            .collect::<Result<_>>()?;
        library.install(
            NewSkill {
                name: name.clone(),
                text: text.clone(),
                files,
                original: Some((text, Vec::new())),
                source: Source { kind: "vesta".into(), label: LABEL.into(), ..Default::default() },
                ..Default::default()
            },
            true,
        )?;
        done.push(name);
    }
    store.save_record(RECORD, &given)?;
    Ok(done)
}
