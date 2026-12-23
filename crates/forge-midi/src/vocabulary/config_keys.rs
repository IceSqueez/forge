pub const NOTE: &str = "note";
pub const CONTROLLER: &str = "controller";
pub const PROGRAM: &str = "program";
pub const CHANNEL: &str = "channel";
pub const DEVICE: &str = "device";
pub(crate) const DIRECTION: &str = "direction";

pub(crate) mod send {
    pub(crate) const PORT: &str = "port";
    pub(crate) const MESSAGE_KIND: &str = "message_kind";
    pub(crate) const NOTE: &str = "note";
    pub(crate) const VELOCITY: &str = "velocity";
    pub(crate) const CONTROLLER: &str = "controller";
    pub(crate) const VALUE: &str = "value";
    pub(crate) const CHANNEL: &str = "channel";
    pub(crate) const RAW_BYTES: &str = "raw_bytes";
}
