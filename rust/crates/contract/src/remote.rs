//! O controle remoto pelo celular: o que a tela de Preferências pede e mostra. O celular não usa estes pedidos.
//! Mudanças (aparelho, pedido de aprovação, aviso) chegam por [`crate::Event::Changed`] com `Domain::Remote`.

use crate::request;

/// Onde o servidor escuta. Nunca existe rede local (LAN): era HTTP sem criptografia.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RemoteBind {
    /// Endereço do Tailscale, mais o próprio computador.
    Tailscale,
    /// Somente este computador.
    #[default]
    Localhost,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct RemoteDevice {
    pub id: String,
    pub name: String,
    pub created_at: i64,
    pub last_seen_at: i64,
    /// Expirado: precisa parear de novo.
    pub expired: bool,
}

/// Quem usa a porta 443 do Tailscale deste computador.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ServeState {
    #[default]
    Free,
    /// Aponta para o VeSTA.
    Ours,
    /// Outra publicação: o VeSTA não toca.
    Foreign,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct TailscaleStatus {
    pub installed: bool,
    pub running: bool,
    pub ip: Option<String>,
    pub dns_name: String,
    pub serve: ServeState,
    /// Foi o VeSTA que publicou (e é ele quem desfaz).
    pub serve_owned: bool,
    pub https_url: Option<String>,
    pub error: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct RemoteStatus {
    pub enabled: bool,
    pub running: bool,
    /// Por que não subiu, quando ligado e parado.
    pub error: String,
    pub bind: RemoteBind,
    pub bind_is_default: bool,
    pub port: u16,
    /// Os endereços em que está escutando.
    pub listening: Vec<String>,
    /// Conexões ao vivo de aparelhos.
    pub clients: usize,
    pub devices: Vec<RemoteDevice>,
    pub tailscale: TailscaleStatus,
    /// Aviso que fica até a próxima mudança feita pela pessoa (ex.: o modo LAN foi removido).
    pub notice: String,
    /// O último aviso de uso ("o aparelho X começou a usar..."), para mostrar na hora.
    pub activity: String,
}

/// Um código de uso único, com o endereço e o QR prontos.
#[derive(Clone, Debug, Default)]
pub struct Pairing {
    pub code: String,
    pub url: String,
    /// Imagem PNG do QR code da `url`.
    pub qr_png: Vec<u8>,
    pub expires_at: i64,
    /// O endereço é HTTPS.
    pub secure: bool,
}

/// Algo que um celular pediu e só acontece com um "sim" neste computador. Mostre sobre qualquer tela; o padrão do
/// botão é Recusar. Sem resposta até `expires_at`, vale como recusa.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RemoteApproval {
    pub id: String,
    pub message: String,
    pub detail: String,
    /// O texto do botão que autoriza.
    pub ok_label: String,
    pub expires_at: i64,
}

pub struct GetRemoteStatus;
/// Só os campos preenchidos mudam.
#[derive(Default)]
pub struct ConfigureRemote {
    pub enabled: Option<bool>,
    pub bind: Option<RemoteBind>,
    pub port: Option<u16>,
}
pub struct CreatePairing;
pub struct RenameDevice {
    pub id: String,
    pub name: String,
}
pub struct RevokeDevice(pub String);
/// Liga ou desfaz o HTTPS pelo `tailscale serve`.
pub struct SetRemoteHttps(pub bool);
pub struct RemoteApprovals;
pub struct AnswerApproval {
    pub id: String,
    pub allow: bool,
}

request! {
    GetRemoteStatus => RemoteStatus;
    ConfigureRemote => RemoteStatus;
    CreatePairing => Pairing;
    RenameDevice => RemoteStatus;
    RevokeDevice => RemoteStatus;
    SetRemoteHttps => RemoteStatus;
    RemoteApprovals => Vec<RemoteApproval>;
    AnswerApproval => ();
}
