#[derive(Debug, Clone)]
pub(crate) struct SourceInfo {
    pub(crate) name: String,
    pub(crate) visible: bool,
    pub(crate) locked: bool,
    pub(crate) audio_db: Option<f32>,
    pub(crate) kind: Option<String>,
}
