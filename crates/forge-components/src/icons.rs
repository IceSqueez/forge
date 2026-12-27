use std::borrow::Cow;
use std::time::Duration;

use gpui::{
    AbsoluteLength, AssetSource, IntoElement, Rgba, SharedString, Styled, TimedTransformation,
    Transformation, svg,
};

const SPINNER_PERIOD: Duration = Duration::from_millis(1200);
const SPINNER_FPS: f32 = 30.0;

macro_rules! tabler_icons {
    ($($variant:ident => $file:literal),+ $(,)?) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        pub enum Icon {
            $($variant),+
        }

        impl Icon {
            pub const ALL: &'static [Icon] = &[$(Icon::$variant),+];

            fn bytes(self) -> &'static [u8] {
                match self {
                    $(Icon::$variant => include_bytes!(concat!("../assets/icons/tabler/", $file))),+
                }
            }

            pub fn path(self) -> &'static str {
                match self {
                    $(Icon::$variant => concat!("tabler/", $file)),+
                }
            }
        }
    };
}

tabler_icons! {
    Home => "home.svg",
    Clock => "clock.svg",
    History => "history.svg",
    Bolt => "bolt.svg",
    Terminal => "terminal-2.svg",
    Broadcast => "broadcast.svg",
    LayoutGrid => "layout-grid.svg",
    Volume => "volume.svg",
    Music => "music.svg",
    Speakerphone => "speakerphone.svg",
    MoodCrazyHappy => "mood-crazy-happy.svg",
    Sparkles => "sparkles.svg",
    UserPlus => "user-plus.svg",
    WaveSine => "wave-sine.svg",
    WaveSawTool => "wave-saw-tool.svg",
    HandClick => "hand-click.svg",
    Ripple => "ripple.svg",
    FileCode => "file-code.svg",
    Server => "server.svg",
    Notebook => "notebook.svg",
    Settings => "settings.svg",
    Users => "users.svg",
    MessageCircle => "message-circle.svg",
    Globe => "globe.svg",
    Activity => "activity.svg",
    Variable => "variable.svg",
    ChevronDown => "chevron-down.svg",
    ChevronUp => "chevron-up.svg",
    ChevronRight => "chevron-right.svg",
    ChevronLeft => "chevron-left.svg",
    Calendar => "calendar.svg",
    Download => "download.svg",
    Plus => "plus.svg",
    Repeat => "repeat.svg",
    Eye => "eye.svg",
    EyeOff => "eye-off.svg",
    BellOff => "bell-off.svg",
    Copy => "copy.svg",
    Pencil => "pencil.svg",
    Edit => "edit.svg",
    Dice => "dice.svg",
    FileText => "file-text.svg",
    Refresh => "refresh.svg",
    AlertTriangle => "alert-triangle.svg",
    AlertCircle => "alert-circle.svg",
    Heartbeat => "heartbeat.svg",
    Lock => "lock.svg",
    X => "x.svg",
    Square => "square.svg",
    Squares => "squares.svg",
    CircleCheck => "circle-check.svg",
    Check => "check.svg",
    InfoCircle => "info-circle.svg",
    Keyboard => "keyboard.svg",
    Folder => "folder.svg",
    FolderOpen => "folder-open.svg",
    Photo => "photo.svg",
    ExternalLink => "external-link.svg",
    PlayerPause => "player-pause.svg",
    PlayerPlay => "player-play.svg",
    PlayerPlayFilled => "player-play-filled.svg",
    PlayerSkipForward => "player-skip-forward.svg",
    PlayerStop => "player-stop.svg",
    TestPipe => "test-pipe.svg",
    Eraser => "eraser.svg",
    Trash => "trash.svg",
    DotsVertical => "dots-vertical.svg",
    CircleDashed => "circle-dashed.svg",
    Loader2 => "loader-2.svg",
    CircleX => "circle-x.svg",
    ArrowBackUp => "arrow-back-up.svg",
    Star => "star.svg",
    StarFilled => "star-filled.svg",
    TargetArrow => "target-arrow.svg",
    Flag => "flag.svg",
    LayoutSidebar => "layout-sidebar.svg",
    Search => "search.svg",
    MoodSad => "mood-sad.svg",
    MoodSmile => "mood-smile.svg",
    MoodTongue => "mood-tongue.svg",
    Send => "send.svg",
    Plug => "plug.svg",
    PlugConnected => "plug-connected.svg",
    ChartLine => "chart-line.svg",
    ArrowRight => "arrow-right.svg",
    Diamond => "diamond.svg",
    ArrowUp => "arrow-up.svg",
    ArrowDown => "arrow-down.svg",
    ArrowBarUp => "arrow-bar-up.svg",
    ArrowBarDown => "arrow-bar-down.svg",
    CircleCheckFilled => "circle-check-filled.svg",
    Circle => "circle.svg",
    Coin => "coin.svg",
    Pin => "pin.svg",
    Code => "code.svg",
    Stack2 => "stack-2.svg",
    Message2Share => "message-2-share.svg",
    Piano => "piano.svg",
    Antenna => "antenna.svg",
    BrandDiscord => "brand-discord.svg",
    Network => "network.svg",
    Cloud => "cloud.svg",
    Cpu => "cpu.svg",
    GripVertical => "grip-vertical.svg",
    Wand => "wand.svg",
    Microphone2 => "microphone-2.svg",
    BrandAws => "brand-aws.svg",
    VolumeOff => "volume-off.svg",
    FilterOff => "filter-off.svg",
    Ban => "ban.svg",
    Replace => "replace.svg",
    DeviceGamepad2 => "device-gamepad-2.svg",
    Tags => "tags.svg",
    Bookmark => "bookmark.svg",
    ChartBar => "chart-bar.svg",
    CrystalBall => "crystal-ball.svg",
    Trophy => "trophy.svg",
    MessageOff => "message-off.svg",
    ClockHour4 => "clock-hour-4.svg",
    UserCheck => "user-check.svg",
    ClockPause => "clock-pause.svg",
    LockOpen => "lock-open.svg",
    Shield => "shield.svg",
    Sword => "sword.svg",
    FlagOff => "flag-off.svg",
    ToggleRight => "toggle-right.svg",
    Message2 => "message-2.svg",
    Businessplan => "businessplan.svg",
    Key => "key.svg",
    Rss => "rss.svg",
    Logout => "logout.svg",
    ArrowLeft => "arrow-left.svg",
    Server2 => "server-2.svg",
    Category => "category.svg",
    User => "user.svg",
    Video => "video.svg",
    Typography => "typography.svg",
    Browser => "browser.svg",
    Movie => "movie.svg",
    ArrowsShuffle => "arrows-shuffle.svg",
    Layout => "layout.svg",
    TransitionRight => "transition-right.svg",
    AspectRatio => "aspect-ratio.svg",
    Adjustments => "adjustments.svg",
    Filter => "filter.svg",
    PlayerTrackNext => "player-track-next.svg",
    CircleDot => "circle-dot.svg",
    DeviceTv => "device-tv.svg",
    PlayerRecord => "player-record.svg",
    DeviceFloppy => "device-floppy.svg",
    Camera => "camera.svg",
    UserCog => "user-cog.svg",
    Layout2 => "layout-2.svg",
    Bell => "bell.svg",
    Frame => "frame.svg",
    ArrowBadgeRight => "arrow-badge-right.svg",
    Link => "link.svg",
    Bug => "bug.svg",
    Coffee => "coffee.svg",
    Apps => "apps.svg",
    PlugOff => "plug-off.svg",
    Power => "power.svg",
    Palette => "palette.svg",
    Language => "language.svg",
    Database => "database.svg",
    ShieldX => "shield-x.svg",
    ShieldOff => "shield-off.svg",
    ShieldQuestion => "shield-question.svg",
    CameraOff => "camera-off.svg",
    BellCheck => "bell-check.svg",
    BellExclamation => "bell-exclamation.svg",
    Messages => "messages.svg",
    Heart => "heart.svg",
    Gift => "gift.svg",
    MicrophoneOff => "microphone-off.svg",
    UserX => "user-x.svg",
    UserMinus => "user-minus.svg",
    UserEdit => "user-edit.svg",
    LayersSubtract => "layers-subtract.svg",
    CirclePlus => "circle-plus.svg",
    CircleMinus => "circle-minus.svg",
    LayoutColumns => "layout-columns.svg",
    Radio => "radio.svg",
    RadioOff => "radio-off.svg",
    BroadcastOff => "broadcast-off.svg",
    Train => "train.svg",
    MusicOff => "music-off.svg",
    CurrencyDollar => "currency-dollar.svg",
    PlugX => "plug-x.svg",
    PhotoOff => "photo-off.svg",
    DiamondOff => "diamond-off.svg",
    Award => "award.svg",
    FilterX => "filter-x.svg",
    DatabaseMinus => "database-minus.svg",
    DatabaseImport => "database-import.svg",
    Clipboard => "clipboard.svg",
    ClipboardText => "clipboard-text.svg",
    TextPlus => "text-plus.svg",
    TextRecognition => "text-recognition.svg",
    TextWrap => "text-wrap.svg",
    LetterCase => "letter-case.svg",
    LetterCaseUpper => "letter-case-upper.svg",
    LetterCaseLower => "letter-case-lower.svg",
    Hourglass => "hourglass.svg",
    ClockEdit => "clock-edit.svg",
    ClockOff => "clock-off.svg",
    ClockMinus => "clock-minus.svg",
    ClockCheck => "clock-check.svg",
    Ruler => "ruler.svg",
    LayoutCards => "layout-cards.svg",
    ToggleLeft => "toggle-left.svg",
    Message => "message.svg",
    Minus => "minus.svg",
    StarOff => "star-off.svg",
    OctagonOff => "octagon-off.svg",
    Switch => "switch.svg",
    PlaylistAdd => "playlist-add.svg",
    PlaylistX => "playlist-x.svg",
    ListCheck => "list-check.svg",
    Subtitles => "subtitles.svg",
    Calculator => "calculator.svg",
    Wifi => "wifi.svg",
    Swords => "swords.svg",
    SwordOff => "sword-off.svg",
    Slash => "slash.svg",
    Slashes => "slashes.svg",
    ArrowBarRight => "arrow-bar-right.svg",
    ArrowForwardUp => "arrow-forward-up.svg",
    Scissors => "scissors.svg",
    ShieldMinus => "shield-minus.svg",
    ShieldPlus => "shield-plus.svg",
    ChartPie => "chart-pie.svg",
    Template => "template.svg",
    UserSearch => "user-search.svg",
    AdjustmentsHorizontal => "adjustments-horizontal.svg",
    PlayerTrackPrev => "player-track-prev.svg",
    Paperclip => "paperclip.svg",
    Regex => "regex.svg",
    Volume2 => "volume-2.svg",
    ArrowsLeftRight => "arrows-left-right.svg",
    Droplet => "droplet.svg",
    ArrowsMove => "arrows-move.svg",
    FilePencil => "file-pencil.svg",
    FileMinus => "file-minus.svg",
    Tag => "tag.svg",
    GitBranch => "git-branch.svg",
    Wind => "wind.svg",
}

impl Icon {
    pub fn from_name(name: &str) -> Self {
        Self::named(name).unwrap_or(Icon::InfoCircle)
    }

    pub fn named(name: &str) -> Option<Self> {
        Some(match name {
            "home" => Icon::Home,
            "clock" | "timer" => Icon::Clock,
            "history" => Icon::History,
            "bolt" | "lightning" | "zap" => Icon::Bolt,
            "terminal" | "terminal-2" => Icon::Terminal,
            "broadcast" | "device-desktop" | "record" | "brand-twitch" | "twitch" | "brand-obs"
            | "obs" => Icon::Broadcast,
            "stack-2" | "stack" | "layers" => Icon::Stack2,
            "code" => Icon::Code,
            "message-2-share" => Icon::Message2Share,
            "piano" => Icon::Piano,
            "antenna" => Icon::Antenna,
            "brand-discord" | "discord" => Icon::BrandDiscord,
            "network" => Icon::Network,
            "layout-grid" | "grid" => Icon::LayoutGrid,
            "apps" => Icon::Apps,
            "volume" | "speaker" => Icon::Volume,
            "music" => Icon::Music,
            "speakerphone" | "megaphone" | "shoutout" => Icon::Speakerphone,
            "mood-crazy-happy" => Icon::MoodCrazyHappy,
            "sparkles" => Icon::Sparkles,
            "user-plus" => Icon::UserPlus,
            "wave-sine" => Icon::WaveSine,
            "wave-saw-tool" => Icon::WaveSawTool,
            "hand-click" => Icon::HandClick,
            "ripple" => Icon::Ripple,
            "file-code" => Icon::FileCode,
            "file-text" => Icon::FileText,
            "server" => Icon::Server,
            "server-2" => Icon::Server2,
            "arrow-left" => Icon::ArrowLeft,
            "notebook" | "journal" | "logs" => Icon::Notebook,
            "settings" | "gear" => Icon::Settings,
            "users" | "people" => Icon::Users,
            "message-circle" | "chat" => Icon::MessageCircle,
            "globe" => Icon::Globe,
            "activity" => Icon::Activity,
            "bug" => Icon::Bug,
            "coffee" | "cup" => Icon::Coffee,
            "rss" => Icon::Rss,
            "variable" | "hash" => Icon::Variable,
            "chevron-down" => Icon::ChevronDown,
            "chevron-up" => Icon::ChevronUp,
            "chevron-right" => Icon::ChevronRight,
            "chevron-left" => Icon::ChevronLeft,
            "calendar" | "calendar-event" | "clock-plus" => Icon::Calendar,
            "send" | "paper-plane" => Icon::Send,
            "mood-smile" | "emoji" | "smile" => Icon::MoodSmile,
            "mood-sad" | "sad" => Icon::MoodSad,
            "mood-tongue" => Icon::MoodTongue,
            "download" => Icon::Download,
            "plus" => Icon::Plus,
            "repeat" | "replay" => Icon::Repeat,
            "arrows-shuffle" | "shuffle" => Icon::ArrowsShuffle,
            "eye" => Icon::Eye,
            "eye-off" | "eye-slash" => Icon::EyeOff,
            "bell-off" | "bell-slash" => Icon::BellOff,
            "copy" => Icon::Copy,
            "square" => Icon::Square,
            "squares" => Icon::Squares,
            "edit" => Icon::Edit,
            "pencil" => Icon::Pencil,
            "dice" => Icon::Dice,
            "script" => Icon::Code,
            "refresh" | "refresh-cw" => Icon::Refresh,
            "loader" | "loader-2" => Icon::Loader2,
            "alert-triangle" | "warning" => Icon::AlertTriangle,
            "filter-off" => Icon::FilterOff,
            "filter" => Icon::Filter,
            "ban" | "forbid" | "prohibited" => Icon::Ban,
            "replace" | "text-replace" => Icon::Replace,
            "alert-circle" => Icon::AlertCircle,
            "heartbeat" => Icon::Heartbeat,
            "lock" => Icon::Lock,
            "key" => Icon::Key,
            "lock-open" | "unlock" => Icon::LockOpen,
            "x" | "close" => Icon::X,
            "circle-check" | "check-circle" | "shield-check" => Icon::CircleCheck,
            "check" => Icon::Check,
            "circle" => Icon::Circle,
            "info-circle" | "info" | "list" | "flag-alert" => Icon::InfoCircle,
            "keyboard" => Icon::Keyboard,
            "folder" => Icon::Folder,
            "folder-open" => Icon::FolderOpen,
            "photo" | "file-image" | "image" | "file-photo" => Icon::Photo,
            "camera" => Icon::Camera,
            "external-link" | "external" => Icon::ExternalLink,
            "player-pause" | "pause" | "pause-circle" => Icon::PlayerPause,
            "player-play" | "play" | "play-circle" => Icon::PlayerPlay,
            "player-play-filled" => Icon::PlayerPlayFilled,
            "player-skip-forward" | "skip-forward" => Icon::PlayerSkipForward,
            "player-stop" | "stop-circle" => Icon::PlayerStop,
            "test-pipe" => Icon::TestPipe,
            "eraser" => Icon::Eraser,
            "trash" | "trash-2" | "delete" => Icon::Trash,
            "dots-vertical" => Icon::DotsVertical,
            "circle-dashed" => Icon::CircleDashed,
            "circle-x" | "x-circle" => Icon::CircleX,
            "arrow-back-up" | "rotate-ccw" | "undo" | "arrow-counterclockwise" | "reply" => {
                Icon::ArrowBackUp
            }
            "star" | "star-fill" | "star-plus" => Icon::Star,
            "target-arrow" | "target" => Icon::TargetArrow,
            "flag" | "flag-fill" => Icon::Flag,
            "layout-sidebar"
            | "sidebar"
            | "layout-sidebar-right"
            | "layout-sidebar-right-collapse" => Icon::LayoutSidebar,
            "search" | "magnifier" | "find" => Icon::Search,
            "plug" | "outlet" => Icon::Plug,
            "plug-off" => Icon::PlugOff,
            "power" => Icon::Power,
            "palette" => Icon::Palette,
            "language" => Icon::Language,
            "database" => Icon::Database,
            "plug-connected" => Icon::PlugConnected,
            "chart-line" | "chart" | "graph" | "line-chart" => Icon::ChartLine,
            "arrow-right" => Icon::ArrowRight,
            "diamond" => Icon::Diamond,
            "coin" | "coins" | "bits" => Icon::Coin,
            "pin" | "pinned" | "thumbtack" => Icon::Pin,
            "arrow-up" => Icon::ArrowUp,
            "arrow-down" => Icon::ArrowDown,
            "arrow-bar-up" | "arrow-to-top" => Icon::ArrowBarUp,
            "arrow-bar-down" | "arrow-to-bottom" => Icon::ArrowBarDown,
            "cloud" => Icon::Cloud,
            "cpu" | "chip" | "processor" => Icon::Cpu,
            "grip-vertical" | "grip" => Icon::GripVertical,
            "wand" | "magic" => Icon::Wand,
            "microphone-2" | "microphone" => Icon::Microphone2,
            "brand-aws" | "aws" => Icon::BrandAws,
            "volume-off" | "mute" => Icon::VolumeOff,
            "device-gamepad-2" | "gamepad" | "game-controller" => Icon::DeviceGamepad2,
            "tags" => Icon::Tags,
            "bookmark" | "marker" => Icon::Bookmark,
            "chart-bar" | "bar-chart" | "poll" => Icon::ChartBar,
            "crystal-ball" | "prediction" => Icon::CrystalBall,
            "trophy" => Icon::Trophy,
            "message-off" => Icon::MessageOff,
            "clock-hour-4" | "slow-mode" => Icon::ClockHour4,
            "user-check" | "unban" => Icon::UserCheck,
            "clock-pause" | "timeout" => Icon::ClockPause,
            "shield" => Icon::Shield,
            "sword" => Icon::Sword,
            "flag-off" => Icon::FlagOff,
            "toggle-right" | "toggle" | "toggle-on" => Icon::ToggleRight,
            "message-2" => Icon::Message2,
            "businessplan" => Icon::Businessplan,
            "logout" | "sign-out" => Icon::Logout,
            "category" => Icon::Category,
            "user" => Icon::User,
            "video" | "clip" => Icon::Video,
            "typography" | "text" => Icon::Typography,
            "browser" | "web" => Icon::Browser,
            "movie" | "film" => Icon::Movie,
            "layout" => Icon::Layout,
            "layout-2" => Icon::Layout2,
            "transition-right" => Icon::TransitionRight,
            "aspect-ratio" => Icon::AspectRatio,
            "adjustments" | "sliders" => Icon::Adjustments,
            "player-track-next" => Icon::PlayerTrackNext,
            "circle-dot" => Icon::CircleDot,
            "device-tv" | "monitor" => Icon::DeviceTv,
            "player-record" => Icon::PlayerRecord,
            "device-floppy" => Icon::DeviceFloppy,
            "user-cog" => Icon::UserCog,
            "bell" => Icon::Bell,
            "frame" => Icon::Frame,
            "arrow-badge-right" => Icon::ArrowBadgeRight,
            "link" | "webhook" => Icon::Link,
            "shield-x" => Icon::ShieldX,
            "shield-off" => Icon::ShieldOff,
            "shield-question" => Icon::ShieldQuestion,
            "camera-off" => Icon::CameraOff,
            "bell-check" => Icon::BellCheck,
            "bell-exclamation" | "bell-alert" => Icon::BellExclamation,
            "messages" => Icon::Messages,
            "heart" => Icon::Heart,
            "gift" => Icon::Gift,
            "microphone-off" => Icon::MicrophoneOff,
            "user-x" => Icon::UserX,
            "user-minus" => Icon::UserMinus,
            "user-edit" | "user-pen" => Icon::UserEdit,
            "layers-subtract" => Icon::LayersSubtract,
            "circle-plus" | "plus-circle" => Icon::CirclePlus,
            "circle-minus" | "minus-circle" => Icon::CircleMinus,
            "layout-columns" => Icon::LayoutColumns,
            "radio" => Icon::Radio,
            "radio-off" => Icon::RadioOff,
            "broadcast-off" => Icon::BroadcastOff,
            "train" => Icon::Train,
            "music-off" => Icon::MusicOff,
            "currency-dollar" => Icon::CurrencyDollar,
            "plug-x" => Icon::PlugX,
            "photo-off" | "image-off" => Icon::PhotoOff,
            "diamond-off" => Icon::DiamondOff,
            "award" => Icon::Award,
            "filter-x" => Icon::FilterX,
            "database-minus" => Icon::DatabaseMinus,
            "database-import" => Icon::DatabaseImport,
            "clipboard" => Icon::Clipboard,
            "clipboard-text" => Icon::ClipboardText,
            "text-plus" => Icon::TextPlus,
            "text-recognition" => Icon::TextRecognition,
            "text-wrap" => Icon::TextWrap,
            "letter-case" => Icon::LetterCase,
            "letter-case-upper" => Icon::LetterCaseUpper,
            "letter-case-lower" => Icon::LetterCaseLower,
            "hourglass" => Icon::Hourglass,
            "clock-edit" => Icon::ClockEdit,
            "clock-off" => Icon::ClockOff,
            "clock-minus" => Icon::ClockMinus,
            "clock-check" => Icon::ClockCheck,
            "ruler" => Icon::Ruler,
            "layout-cards" => Icon::LayoutCards,
            "toggle-left" | "toggle-off" => Icon::ToggleLeft,
            "message" => Icon::Message,
            "minus" => Icon::Minus,
            "star-off" | "star-minus" => Icon::StarOff,
            "octagon-off" | "octagon-x" => Icon::OctagonOff,
            "switch" => Icon::Switch,
            "playlist-add" | "list-plus" => Icon::PlaylistAdd,
            "playlist-x" | "list-minus" => Icon::PlaylistX,
            "list-check" | "list-checks" => Icon::ListCheck,
            "subtitles" => Icon::Subtitles,
            "calculator" => Icon::Calculator,
            "wifi" => Icon::Wifi,
            "swords" | "raid" => Icon::Swords,
            "sword-off" | "raid-cancel" => Icon::SwordOff,
            "slash" => Icon::Slash,
            "slashes" | "slash-off" => Icon::Slashes,
            "arrow-bar-right" | "arrow-out" => Icon::ArrowBarRight,
            "arrow-forward-up" | "arrow-redo" => Icon::ArrowForwardUp,
            "scissors" => Icon::Scissors,
            "shield-minus" => Icon::ShieldMinus,
            "shield-plus" => Icon::ShieldPlus,
            "chart-pie" => Icon::ChartPie,
            "template" => Icon::Template,
            "user-search" => Icon::UserSearch,
            "adjustments-horizontal" => Icon::AdjustmentsHorizontal,
            "player-track-prev" => Icon::PlayerTrackPrev,
            "paperclip" => Icon::Paperclip,
            "regex" => Icon::Regex,
            "volume-2" => Icon::Volume2,
            "arrows-left-right" | "arrows-right-left" => Icon::ArrowsLeftRight,
            "droplet" => Icon::Droplet,
            "arrows-move" => Icon::ArrowsMove,
            "file-pencil" | "file-edit" => Icon::FilePencil,
            "file-minus" => Icon::FileMinus,
            "tag" => Icon::Tag,
            "git-branch" => Icon::GitBranch,
            "wind" => Icon::Wind,
            _ => return None,
        })
    }
}

pub struct IconAssets;

impl AssetSource for IconAssets {
    fn load(&self, path: &str) -> gpui::Result<Option<Cow<'static, [u8]>>> {
        Ok(Icon::ALL
            .iter()
            .find(|icon| icon.path() == path)
            .map(|icon| Cow::Borrowed(icon.bytes())))
    }

    fn list(&self, path: &str) -> gpui::Result<Vec<SharedString>> {
        Ok(Icon::ALL
            .iter()
            .map(|icon| icon.path())
            .filter(|icon_path| icon_path.starts_with(path))
            .map(SharedString::from)
            .collect())
    }
}

pub fn icon(icon: Icon, size: impl Into<AbsoluteLength>, color: Rgba) -> impl IntoElement {
    svg()
        .flex_none()
        .size(size.into())
        .path(icon.path())
        .text_color(color)
}

pub fn spinner(glyph: Icon, size: impl Into<AbsoluteLength>, color: Rgba) -> impl IntoElement {
    svg()
        .flex_none()
        .size(size.into())
        .path(glyph.path())
        .text_color(color)
        .with_timed_transformation(
            TimedTransformation::rotation(SPINNER_PERIOD, Transformation::default())
                .with_max_fps(SPINNER_FPS),
        )
}

#[cfg(test)]
mod tests {
    use gpui::{
        AssetSource, Context, InteractiveElement, IntoElement, ParentElement, Render, Styled,
        TestAppContext, Window, div, px, size,
    };

    use rstest::rstest;

    use super::{Icon, IconAssets, spinner};
    use crate::palette::FORGE_DEFAULT;

    const SPINNER_SIDE: f32 = 18.0;
    const SPINNERS: [&str; 2] = ["first-spinner", "second-spinner"];

    struct Spinners;

    impl Render for Spinners {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
                .flex()
                .items_start()
                .children(SPINNERS.map(|selector| {
                    div().debug_selector(|| selector.to_owned()).child(spinner(
                        Icon::Loader2,
                        px(SPINNER_SIDE),
                        FORGE_DEFAULT.text_primary,
                    ))
                }))
        }
    }

    #[gpui::test]
    fn spinners_without_ids_paint_at_requested_size(cx: &mut TestAppContext) {
        let (_, vcx) = cx.add_window_view(|_, _| Spinners);
        vcx.run_until_parked();

        let painted = SPINNERS.map(|selector| vcx.debug_bounds(selector).map(|bounds| bounds.size));

        let expected = Some(size(px(SPINNER_SIDE), px(SPINNER_SIDE)));
        assert_eq!(painted, [expected, expected]);
    }

    mod from_name {
        use super::*;

        #[rstest]
        #[case::home("home", Icon::Home)]
        #[case::bolt("bolt", Icon::Bolt)]
        #[case::lightning_alias("lightning", Icon::Bolt)]
        #[case::x("x", Icon::X)]
        #[case::close_alias("close", Icon::X)]
        #[case::edit("edit", Icon::Edit)]
        #[case::gear_alias("gear", Icon::Settings)]
        fn resolves_name_or_alias(#[case] name: &str, #[case] expected: Icon) {
            assert_eq!(Icon::from_name(name), expected);
        }

        #[rstest]
        #[case::empty("")]
        #[case::unknown("definitely-not-a-real-icon")]
        fn falls_back_to_info_circle_when_unknown(#[case] name: &str) {
            assert_eq!(Icon::from_name(name), Icon::InfoCircle);
        }
    }

    mod icon_assets {
        use super::*;

        #[test]
        fn load_returns_bytes_for_known_path() {
            let loaded = IconAssets.load(Icon::Home.path()).unwrap();
            assert!(
                matches!(loaded, Some(bytes) if !bytes.is_empty()),
                "known icon path did not resolve to non-empty bytes"
            );
        }

        #[test]
        fn load_returns_none_for_unknown_path() {
            let loaded = IconAssets.load("tabler/does-not-exist.svg").unwrap();
            assert!(loaded.is_none());
        }

        #[test]
        fn no_two_icons_share_asset_path() {
            let mut seen: std::collections::HashMap<&str, Icon> = std::collections::HashMap::new();
            for icon in Icon::ALL {
                let clash = seen.insert(icon.path(), *icon);
                assert!(
                    clash.is_none(),
                    "{icon:?} reuses the asset path of {clash:?}: {}",
                    icon.path(),
                );
            }
        }
    }
}
