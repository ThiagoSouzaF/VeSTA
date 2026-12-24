//! Cria o .zip do backup, sempre em fluxo: o banco (uma cópia consistente, sem o pareamento do celular), as pastas e a
//! cópia legível.

use std::{
    collections::HashSet,
    fs::File,
    io::{self, BufReader, BufWriter, Write},
    path::{Path, PathBuf},
    time::Duration,
};

use anyhow::{Context, Result};
use chrono::{Local, TimeZone, Utc};
use rusqlite::{Connection, OpenFlags, backup::Backup};
use vesta_contract::{
    backup::{Counts, Manifest},
    project::Project,
};
use vesta_store::Store;
use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

use crate::{crypto, files, folder::PREFIX, readable};

/// Formato do arquivo. O app Electron (formato 1) recusa este e pede para atualizar.
pub const FORMAT: u32 = 2;
pub const DB: &str = "vesta.db";
const PAGE: usize = 200;
/// Arquivos deste computador: o servidor de memória, a chave dele e a fila de eventos.
const LOCAL: [&str; 4] = ["vesta-server.json", "vesta-server.pid", ".serve.lock", "hook-spool"];

struct Zip(ZipWriter<BufWriter<File>>);

impl Zip {
    fn start(&mut self, name: &str, size: u64) -> Result<()> {
        let lower = name.to_ascii_lowercase();
        let packed = [".png", ".jpg", ".jpeg", ".gif", ".webp", ".zip", ".pdf", ".gz"];
        let method = if packed.iter().any(|e| lower.ends_with(e)) {
            CompressionMethod::Stored
        } else {
            CompressionMethod::Deflated
        };
        let options =
            SimpleFileOptions::default().compression_method(method).large_file(size >= u64::from(u32::MAX));
        Ok(self.0.start_file(name, options)?)
    }

    fn text(&mut self, name: &str, text: &str) -> Result<()> {
        self.start(name, text.len() as u64)?;
        Ok(self.0.write_all(text.as_bytes())?)
    }

    fn file(&mut self, name: &str, path: &Path) -> Result<()> {
        let file = File::open(path).with_context(|| format!("Não deu para ler {}", path.display()))?;
        self.start(name, file.metadata()?.len())?;
        io::copy(&mut BufReader::new(file), &mut self.0)?;
        Ok(())
    }

    /// Copia uma pasta para `prefix` e devolve os nomes relativos.
    fn tree(&mut self, prefix: &str, root: &Path, skip: &dyn Fn(&str) -> bool) -> Result<Vec<String>> {
        let found = files::walk(root, skip)?;
        for (name, path) in &found {
            self.file(&format!("{prefix}{name}"), path)?;
        }
        Ok(found.into_iter().map(|(name, _)| name).collect())
    }
}

/// Escreve o backup em `folder` e devolve o arquivo. `work` é onde ficam os temporários: na pasta de dados, para nada
/// sem senha passar pela pasta de backups (que pode ser sincronizada).
pub fn create(
    store: &Store,
    data_dir: &Path,
    folder: &Path,
    password: Option<&str>,
    now: i64,
) -> Result<PathBuf> {
    std::fs::create_dir_all(folder).with_context(|| format!("Não deu para criar {}", folder.display()))?;
    let work = tempfile::Builder::new().prefix("backup-").tempdir_in(data_dir)?;
    let zip_file = work.path().join("backup.zip");
    let mut zip = Zip(ZipWriter::new(BufWriter::new(File::create(&zip_file)?)));

    let db = work.path().join(DB);
    store.snapshot(&db)?;
    strip_pairing(&db)?;
    let (chats, projects) = conversations(&mut zip, &db)?;
    let mut counts = Counts { chats, ..Counts::default() };
    zip.file(&format!("restaurar/{DB}"), &db)?;

    let memory = data_dir.join("memory");
    counts.wiki_pages = wiki(&mut zip, &memory.join("wiki"), &projects)?;
    let has_memory = memory_folder(&mut zip, &memory, work.path())?;
    let drafts = |name: &str| name == "_staging";
    counts.attachments = zip.tree("restaurar/anexos/", &data_dir.join("attachments"), &drafts)?.len();
    let pending = |name: &str| name.ends_with(".novo") || name == ".bin";
    let folders =
        |names: Vec<String>| names.iter().filter_map(|n| n.split_once('/')).map(|p| p.0.to_owned()).collect();
    let skills: HashSet<String> =
        folders(zip.tree("restaurar/skills/", &data_dir.join("skills"), &pending)?);
    counts.skills = skills.len();
    let systems: HashSet<String> =
        folders(zip.tree("restaurar/sistemas/", &data_dir.join("systems"), &pending)?);
    counts.systems = systems.len();
    let scenes = data_dir.join("team-scenes");
    let other = |name: &str| !name.ends_with(".html");
    counts.team_scenes = zip.tree("restaurar/cenas-equipes/", &scenes, &other)?.len();

    let manifest = Manifest {
        format: FORMAT,
        created_at: now,
        app_version: env!("CARGO_PKG_VERSION").into(),
        counts,
        memory: has_memory,
    };
    zip.text("restaurar/manifesto.json", &serde_json::to_string_pretty(&manifest)?)?;
    zip.text("LEIA-ME.md", &readable::readme(&manifest))?;
    zip.0.finish()?.flush()?;
    publish(&zip_file, folder, password, now)
}

/// O pareamento do celular nunca sai deste computador. O VACUUM apaga também os bytes.
fn strip_pairing(db: &Path) -> Result<()> {
    let db = Connection::open(db)?;
    db.execute_batch("PRAGMA journal_mode = DELETE; DELETE FROM records WHERE key = 'remote'; VACUUM;")?;
    Ok(())
}

/// As conversas em Markdown, por projeto, mais as preferências. Lê uma página de mensagens por vez.
fn conversations(zip: &mut Zip, db: &Path) -> Result<(usize, Vec<Project>)> {
    let store = Store::open(db)?;
    let projects: Vec<Project> = store.docs("projects")?;
    zip.text("preferencias.md", &readable::preferences(&store.docs("memories")?, &projects))?;
    let chats = store.chats()?;
    let mut used = HashSet::new();
    for chat in &chats {
        let project = chat.project_id.as_deref().map_or("pessoal", |id| project_name(&projects, id));
        let date = Utc.timestamp_millis_opt(chat.created_at).single().unwrap_or_default().format("%Y-%m-%d");
        let mut name =
            format!("conversas/{}/{date}-{}", files::slug(project, 40), files::slug(&chat.title, 60));
        if !used.insert(name.clone()) {
            name = format!("{name}-{}", files::slug(&chat.id, 40));
            used.insert(name.clone());
        }
        // As páginas vêm da mais nova para a mais antiga: primeiro acha onde cada uma começa.
        let mut starts = vec![None];
        while let Some(before) =
            store.messages(&chat.id, *starts.last().expect("começa com um"), PAGE)?.before
        {
            starts.push(Some(before));
        }
        zip.start(&format!("{name}.md"), 0)?;
        zip.0.write_all(readable::chat_head(chat, project).as_bytes())?;
        for start in starts.into_iter().rev() {
            for message in store.messages(&chat.id, start, PAGE)?.messages {
                zip.0.write_all(readable::message(chat, &message).as_bytes())?;
            }
        }
    }
    Ok((chats.len(), projects))
}

fn project_name<'a>(projects: &'a [Project], id: &str) -> &'a str {
    if id == "inbox" {
        return "pessoal";
    }
    projects.iter().find(|p| p.id == id).map_or("projeto-removido", |p| &p.name)
}

/// As páginas da memória com o nome do projeto no lugar dos códigos internos.
fn wiki(zip: &mut Zip, root: &Path, projects: &[Project]) -> Result<usize> {
    let pages = files::walk(root, &|name| name.rsplit('/').next().is_some_and(|n| n.starts_with('.')))?;
    let mut count = 0;
    for (name, path) in &pages {
        if !name.ends_with(".md") || name.ends_with("_meta.md") {
            continue;
        }
        let mut parts = Vec::new();
        let mut dir = root.to_path_buf();
        let mut pieces = name.split('/').peekable();
        while let Some(piece) = pieces.next() {
            dir.push(piece);
            let meta = pieces.peek().and_then(|_| std::fs::read_to_string(dir.join("_meta.md")).ok());
            match meta {
                // O manifesto de um projeto troca o código pelo nome; o do nível de cima some do caminho.
                Some(meta) => parts.extend(
                    meta.lines()
                        .find_map(|l| l.strip_prefix("project:"))
                        .map(|p| files::slug(project_name(projects, p.trim()), 40)),
                ),
                None => parts.push(piece.to_owned()),
            }
        }
        zip.file(&format!("memoria-ia/{}", parts.join("/")), path)?;
        count += 1;
    }
    Ok(count)
}

/// A pasta da memória para restaurar. Os bancos vão pela cópia online do SQLite, consistente mesmo em uso.
fn memory_folder(zip: &mut Zip, root: &Path, work: &Path) -> Result<bool> {
    let skip = |name: &str| {
        let leaf = name.rsplit('/').next().unwrap_or(name);
        LOCAL.iter().any(|l| leaf.starts_with(l))
            || ["-wal", "-shm", "-journal"].iter().any(|e| leaf.ends_with(e))
    };
    let found = files::walk(root, &skip)?;
    let copy = work.join("memory.db");
    for (name, path) in &found {
        let entry = format!("restaurar/memoria/{name}");
        if is_database(path) {
            let source = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
            let mut target = Connection::open(&copy)?;
            Backup::new(&source, &mut target)?
                .run_to_completion(256, Duration::from_millis(5), None)
                .with_context(|| format!("Não deu para copiar o banco da memória {name}"))?;
            drop(target);
            zip.file(&entry, &copy)?;
            std::fs::remove_file(&copy)?;
        } else {
            zip.file(&entry, path)?;
        }
    }
    Ok(!found.is_empty())
}

fn is_database(path: &Path) -> bool {
    let mut head = [0u8; 16];
    File::open(path).and_then(|mut f| io::Read::read_exact(&mut f, &mut head)).is_ok()
        && &head == b"SQLite format 3\0"
}

/// Leva o .zip pronto para a pasta, protegendo se houver senha. Grava ao lado e renomeia: um sincronizador nunca envia
/// meio arquivo.
fn publish(zip: &Path, folder: &Path, password: Option<&str>, now: i64) -> Result<PathBuf> {
    let stamp = Local.timestamp_millis_opt(now).single().unwrap_or_default().format("%Y-%m-%d-%H%M");
    let ext = if password.is_some() { "vesta" } else { "zip" };
    let mut file = folder.join(format!("{PREFIX}{stamp}.{ext}"));
    for n in 2.. {
        if !file.exists() {
            break;
        }
        file = folder.join(format!("{PREFIX}{stamp}-{n}.{ext}"));
    }
    let part = file.with_extension(format!("{ext}.parcial"));
    let written = (|| -> Result<()> {
        let mut input = BufReader::new(File::open(zip)?);
        let mut output = File::create(&part)?;
        match password {
            Some(password) => crypto::encrypt(&mut input, &mut output, password)?,
            None => _ = io::copy(&mut input, &mut output)?,
        }
        output.sync_all()?;
        Ok(std::fs::rename(&part, &file)?)
    })();
    if written.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    written.context("Não deu para gravar o backup na pasta escolhida")?;
    Ok(file)
}
