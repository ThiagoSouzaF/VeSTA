//! Preferências e backup.

use anyhow::{Context, Result, bail};
use chrono::DateTime;
use serde_json::{Map, Value, json};
use vesta_contract::{backup::*, chat::ChatHead, settings::*};
use vesta_hub::Hub;

use crate::tool::{Tool, object, string};

pub const SECTIONS: [&str; 7] = ["appearance", "memory", "follow", "backup", "remote", "data", "updates"];
const FOLLOW_MINUTES: [u64; 7] = [15, 30, 60, 120, 240, 480, 720];
const FOLLOW_MAX: [u64; 6] = [1, 2, 3, 5, 8, 10];

/// O que uma conversa pode mudar, com os valores aceitos.
fn fields() -> Value {
    let flag = |description: &str| json!({ "type": "boolean", "description": description });
    json!({
        "theme": { "type": "string", "enum": ["ink", "paper"],
            "description": "Tema: ink (Tinta Mangá), paper (claro)." },
        "fontScale": { "type": "number", "minimum": 0.8, "maximum": 1.6,
            "description": "Zoom do texto: 0.8 a 1.6 (1 = 100%)." },
        "mascot": flag("Mostrar a mascote Vesta."),
        "memoryEnabled": flag("Usar a memória compartilhada (AI Memory) nas conversas."),
        "capture": flag("Aprender com as conversas (cada conversa vira uma sessão no AI Memory)."),
        "memoryTools": flag("As IAs podem consultar e gravar na memória por ferramentas."),
        "followMinutes": { "type": "integer", "enum": FOLLOW_MINUTES,
            "description": "Acompanhar processos em segundo plano por até N minutos." },
        "followMax": { "type": "integer", "enum": FOLLOW_MAX,
            "description": "Conversas acompanhadas ao mesmo tempo." },
        "backupAuto": { "type": "string", "enum": ["off", "daily", "weekly"],
            "description": "Backup automático: off, daily, weekly." },
        "backupKeep": { "type": "integer", "enum": KEEP,
            "description": "Quantos backups manter (no computador e no Drive)." },
        "backupDrive": flag("Enviar cada backup ao Google Drive (precisa estar conectado em Preferências)."),
    })
}

pub fn tools() -> Vec<Tool> {
    let nothing = || object(json!({}), &[]);
    let mut section = string("Seção de Preferências.");
    section["enum"] = json!(SECTIONS);
    vec![
        Tool::new(
            "vesta_settings_get",
            "Preferências atuais do VeSTA, com os valores aceitos por vesta_settings_update.",
            nothing(),
        ),
        Tool::new(
            "vesta_settings_update",
            "Altera preferências do VeSTA. Mande só o que a pessoa pediu para mudar. Para conectar o Google Drive, escolher pastas, restaurar backup ou o controle pelo celular, use vesta_open_settings: isso só a pessoa faz.",
            object(fields(), &[]),
        ),
        Tool::new(
            "vesta_backup_now",
            "Faz um backup agora (.zip local e, se conectado, cópia no Google Drive).",
            nothing(),
        ),
        Tool::new(
            "vesta_backup_list",
            "Lista os backups recentes: no computador e no Google Drive.",
            nothing(),
        ),
        Tool::new(
            "vesta_open_settings",
            "Abre a tela Preferências na seção pedida, para a pessoa fazer o que só ela pode (login no Google, restaurar, pastas, celular).",
            object(json!({ "section": section }), &["section"]),
        ),
    ]
}

fn iso(at: i64) -> Option<String> {
    DateTime::from_timestamp_millis(at).filter(|_| at > 0).map(|t| t.to_rfc3339())
}

/// O que se pode ler das Preferências, sem segredos.
async fn snapshot(hub: &Hub) -> Result<Value> {
    let s = hub.ask(GetSettings).await?;
    let on = |key: &str| s.extra.get(key) != Some(&Value::Bool(false));
    let theme = if s.theme == Theme::Paper { "paper" } else { "ink" };
    let accepted: Map<String, Value> = fields()
        .as_object()
        .into_iter()
        .flatten()
        .map(|(key, def)| {
            let values = def.get("enum").cloned().unwrap_or_else(|| match def.get("minimum") {
                Some(min) => json!([min, def["maximum"]]),
                None => def["type"].clone(),
            });
            (key.clone(), values)
        })
        .collect();
    let mut out = json!({
        "aparencia": { "theme": theme,
            "themeName": if theme == "paper" { "Papel" } else { "Tinta Mangá" },
            "fontScale": (f64::from(s.font_scale) * 10.0).round() / 10.0, "mascot": s.mascot },
        "memoria": { "memoryEnabled": s.memory_enabled, "capture": on("capture"),
            "memoryTools": on("memoryTools") },
        "segundoPlano": { "followMinutes": s.follow_minutes, "followMax": s.follow_max },
        "valoresAceitos": accepted,
    });
    // Sem o serviço de backup as outras preferências continuam legíveis.
    if let Ok(b) = hub.ask(GetBackupState).await {
        out["backup"] = json!({
            "backupAuto": b.config.auto, "backupKeep": b.config.keep, "backupDrive": b.config.drive,
            "pasta": b.folder, "protegidoPorSenha": b.protected, "ultimo": iso(b.last.last_at),
            "googleDrive": { "configurado": b.drive.configured, "conectado": b.drive.connected,
                "conta": b.drive.email },
        });
    }
    Ok(out)
}

fn lookup<'a>(snapshot: &'a Value, key: &str) -> &'a Value {
    let groups = snapshot.as_object().into_iter().flatten().filter(|(name, _)| *name != "valoresAceitos");
    groups.filter_map(|(_, group)| group.get(key)).next().unwrap_or(&Value::Null)
}

fn check(key: &str, value: &Value, def: &Value) -> Result<()> {
    if let Some(accepted) = def["enum"].as_array() {
        if !accepted.contains(value) {
            bail!("{key}: valor não aceito");
        }
    } else if def["type"] == "boolean" && !value.is_boolean() {
        bail!("{key}: use true/false");
    } else if def["type"] == "number" && !value.is_number() {
        bail!("{key}: use um número");
    }
    Ok(())
}

async fn update(hub: &Hub, chat: &ChatHead, args: Value) -> Result<Value> {
    let fields = fields();
    let changes = args.as_object().filter(|a| !a.is_empty()).context("Nada para mudar")?;
    for (key, value) in changes {
        check(key, value, &fields[key])?;
    }
    let before = snapshot(hub).await?;
    let (backup, app): (Vec<_>, Vec<_>) = changes.iter().partition(|(key, _)| key.starts_with("backup"));
    if !app.is_empty() {
        let mut settings = serde_json::to_value(hub.ask(GetSettings).await?)?;
        for (key, value) in app {
            settings[key.as_str()] = value.clone();
        }
        hub.ask(SaveSettings(serde_json::from_value(settings)?)).await?;
    }
    if !backup.is_empty() {
        let mut config = serde_json::to_value(hub.ask(GetBackupState).await?.config)?;
        for (key, value) in backup {
            // backupAuto -> auto
            let name = key.trim_start_matches("backup").to_lowercase();
            config[name] = value.clone();
        }
        hub.ask(SaveBackupConfig(serde_json::from_value(config)?)).await?;
    }
    let after = snapshot(hub).await?;
    let changed: Map<String, Value> = changes
        .keys()
        .filter(|key| lookup(&before, key) != lookup(&after, key))
        .map(|key| (key.clone(), lookup(&after, key).clone()))
        .collect();
    if !changed.is_empty() {
        let list: Vec<String> = changed.iter().map(|(k, v)| format!("{k} → {v}")).collect();
        super::notice(hub, chat, format!("mudou: {}", list.join(", "))).await;
    }
    Ok(json!({ "ok": true, "alterado": changed, "preferencias": after }))
}

async fn backup_now(hub: &Hub, chat: &ChatHead) -> Result<Value> {
    super::notice(hub, chat, "pediu um backup.".into()).await;
    let state = hub.ask(BackupNow).await?;
    let last = state.last;
    let drive = if last.drive_at >= last.last_at && !last.drive_file.is_empty() {
        json!({ "enviado": last.drive_file })
    } else if last.drive_error.is_empty() {
        json!("não conectado ou desligado")
    } else {
        json!(last.drive_error)
    };
    let mut out = json!({ "ok": true, "arquivo": last.last_file, "tamanhoBytes": last.last_size,
        "googleDrive": drive });
    if !last.last_warning.is_empty() {
        out["aviso"] = json!(last.last_warning);
    }
    Ok(out)
}

async fn backup_list(hub: &Hub) -> Result<Value> {
    let state = hub.ask(GetBackupState).await?;
    let local: Vec<Value> = hub
        .ask(ListBackups)
        .await?
        .into_iter()
        .map(|b| json!({ "nome": b.name, "tamanhoBytes": b.size, "em": iso(b.modified_at) }))
        .collect();
    let drive = if !state.drive.connected {
        json!("não conectado")
    } else {
        match hub.ask(DriveBackups).await {
            Ok(files) => files
                .into_iter()
                .take(10)
                .map(|f| {
                    json!({ "nome": f.name, "tamanhoBytes": f.size, "em": iso(f.created_at),
                    "computador": f.computer })
                })
                .collect(),
            Err(e) => json!(format!("erro: {e}")),
        }
    };
    Ok(json!({ "pasta": state.folder, "computador": local, "googleDrive": drive }))
}

pub async fn call(hub: &Hub, chat: &ChatHead, name: &str, args: Value) -> Result<Value> {
    match name {
        "vesta_settings_get" => snapshot(hub).await,
        "vesta_settings_update" => update(hub, chat, args).await,
        "vesta_backup_now" => backup_now(hub, chat).await,
        "vesta_backup_list" => backup_list(hub).await,
        _ => bail!("Ferramenta indisponível: {name}"),
    }
}
