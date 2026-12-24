//! Sistemas entre as skills que as IAs já têm: skills que vieram juntas. Sinais, do mais forte ao mais fraco: mesmo
//! plugin, mesmo checkout git, nomes com o mesmo prefixo e textos que se citam.

use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

use vesta_contract::{
    skills::NativeSkill,
    systems::{FoundSystem, FoundSystemSkill},
};

use super::sources::{git_info, guess_entry, guess_name, mentions_of};
use crate::{disk, native};

const HEAD_BYTES: u64 = 16_384;

#[derive(Default)]
struct Group<'a> {
    name: String,
    label: String,
    remote: String,
    commit: String,
    signals: Vec<&'static str>,
    providers: Vec<vesta_contract::ai::Provider>,
    skills: BTreeMap<&'a str, &'a NativeSkill>,
}

impl<'a> Group<'a> {
    fn add(&mut self, item: &'a NativeSkill, signal: &'static str) {
        if !self.providers.contains(&item.provider) {
            self.providers.push(item.provider);
        }
        if !self.signals.contains(&signal) {
            self.signals.push(signal);
        }
        self.skills.entry(&item.name).or_insert(item);
    }
}

fn real(path: &Path) -> PathBuf {
    fs::canonicalize(path).unwrap_or_else(|_| path.to_owned())
}

pub fn detect(items: &[NativeSkill]) -> Vec<FoundSystem> {
    let mut groups: BTreeMap<String, Group> = BTreeMap::new();
    let mut loose: Vec<&NativeSkill> = Vec::new();
    for item in items {
        if let Some(plugin) = item.label.strip_prefix("plugin ") {
            let group = groups.entry(format!("plugin:{}", item.label)).or_default();
            (group.name, group.label) = (plugin.to_owned(), item.label.clone());
            group.add(item, "plugin");
            continue;
        }
        let dir = Path::new(&item.dir);
        // A pasta da própria IA não é uma origem (um repositório de dotfiles com o ~/.claude, por exemplo).
        let git = git_info(&real(dir)).filter(|g| dir.parent().map(real) != Some(real(&g.root)));
        let Some(git) = git else {
            loose.push(item);
            continue;
        };
        let group = groups.entry(format!("git:{}", git.root.to_string_lossy().to_lowercase())).or_default();
        group.name = disk::file_name(&git.root);
        group.label = if git.remote.is_empty() {
            git.root.to_string_lossy().trim_start_matches(r"\\?\").to_owned()
        } else {
            git.remote.clone()
        };
        (group.remote, group.commit) = (git.remote, git.commit);
        group.add(item, "git");
    }
    // Nomes pendurados num deles, na mesma pasta da mesma IA.
    let same_place = |a: &NativeSkill, b: &NativeSkill| {
        a.provider == b.provider && Path::new(&a.dir).parent() == Path::new(&b.dir).parent()
    };
    for root in &loose {
        let prefix = format!("{}-", root.name);
        let kids: Vec<_> =
            loose.iter().filter(|o| same_place(root, o) && o.name.starts_with(&prefix)).collect();
        if kids.is_empty() {
            continue;
        }
        let group = groups.entry(format!("prefix:{}", root.name)).or_default();
        (group.name, group.label) = (root.name.clone(), root.label.clone());
        group.add(root, "prefixo");
        kids.into_iter().for_each(|kid| group.add(kid, "prefixo"));
    }
    let mut out: Vec<FoundSystem> =
        groups.into_iter().filter(|(_, g)| g.skills.len() >= 2).map(|(key, g)| found(key, g)).collect();
    out.sort_by_key(|s| std::cmp::Reverse(s.skills.len()));
    out
}

fn found(key: String, mut group: Group) -> FoundSystem {
    let texts: Vec<(&str, String)> = group
        .skills
        .values()
        .map(|s| (s.name.as_str(), native::head(&Path::new(&s.dir).join("SKILL.md"), HEAD_BYTES)))
        .collect();
    let pairs: Vec<(&str, &str)> = texts.iter().map(|(n, t)| (*n, t.as_str())).collect();
    if pairs.iter().any(|(name, _)| mentions_of(&pairs, name) > 0) {
        group.signals.push("citações");
    }
    let entry = guess_entry(&pairs);
    let names: Vec<&str> = pairs.iter().map(|p| p.0).collect();
    FoundSystem {
        key,
        name: guess_name(&names, &entry, &group.name),
        label: group.label,
        providers: group.providers,
        remote: group.remote,
        commit: group.commit,
        signals: group.signals.into_iter().map(str::to_owned).collect(),
        entry,
        skills: group
            .skills
            .values()
            .map(|s| FoundSystemSkill {
                name: s.name.clone(),
                description: s.description.clone(),
                dir: s.dir.clone(),
            })
            .collect(),
    }
}
