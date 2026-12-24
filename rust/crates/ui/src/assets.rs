use std::borrow::Cow;

use gpui_kit::{App, AssetSource, SharedString, TextRenderingMode, assets::icon_assets};

/// As imagens e os ícones do VeSTA, e os ícones do kit no que não for nosso.
pub struct Assets;

// O kit só embute os ícones dos componentes dele: um ícone novo numa tela entra aqui.
icon_assets!(
    Icons,
    [
        AArrowDown,
        AArrowUp,
        Activity,
        ArrowLeft,
        ArrowRight,
        ArrowUp,
        BookOpen,
        Bot,
        Boxes,
        Brain,
        ChartColumn,
        Check,
        ChevronDown,
        ChevronRight,
        ChevronsDownUp,
        ChevronsUpDown,
        Copy,
        Download,
        Eye,
        FileText,
        Folder,
        FolderOpen,
        FolderPlus,
        FolderTree,
        Github,
        Globe,
        House,
        Image,
        Layers,
        LayoutGrid,
        LoaderCircle,
        MessageSquare,
        Mic,
        Network,
        Paperclip,
        Pencil,
        Plus,
        RefreshCw,
        Search,
        Server,
        Settings,
        ShieldAlert,
        Square,
        Swords,
        Terminal,
        Trash,
        TriangleAlert,
        Wrench,
        X,
        Zap,
    ]
);

macro_rules! embed {
    ($($path:literal),+ $(,)?) => {
        [$(($path, include_bytes!(concat!("../assets/", $path)).as_slice())),+]
    };
}

const FILES: [(&str, &[u8]); 8] = embed![
    "mascot/mark-128.webp",
    "mascot/full.webp",
    "mascot/state-idle.webp",
    "mascot/state-thinking.webp",
    "mascot/state-working.webp",
    "mascot/state-success.webp",
    "mascot/state-error.webp",
    "mascot/state-sleeping.webp",
];
const FONTS: [(&str, &[u8]); 5] = embed![
    "fonts/SpaceGrotesk-400.ttf",
    "fonts/SpaceGrotesk-500.ttf",
    "fonts/SpaceGrotesk-700.ttf",
    "fonts/SpaceMono-400.ttf",
    "fonts/SpaceMono-700.ttf",
];

impl AssetSource for Assets {
    fn load(&self, path: &str) -> gpui_kit::Result<Option<Cow<'static, [u8]>>> {
        match FILES.iter().find(|(name, _)| *name == path) {
            Some((_, bytes)) => Ok(Some(Cow::Borrowed(bytes))),
            None => match Icons.load(path)? {
                Some(icon) => Ok(Some(icon)),
                None => gpui_kit::assets::Assets.load(path),
            },
        }
    }
    fn list(&self, path: &str) -> gpui_kit::Result<Vec<SharedString>> {
        gpui_kit::assets::Assets.list(path)
    }
}

pub fn load_fonts(cx: &mut App) {
    let fonts = FONTS.iter().map(|(_, bytes)| Cow::Borrowed(*bytes)).collect();
    // Sem elas o Windows usa a fonte padrão: feio, mas o app abre.
    let _ = cx.text_system().add_fonts(fonts);
    // Sem as franjas coloridas do ClearType: aqui tudo é tinta.
    cx.set_text_rendering_mode(TextRenderingMode::Grayscale);
}
