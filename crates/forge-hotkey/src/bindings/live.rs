use crate::backend::HotkeyId;
use crate::client::HotkeyClient;

pub fn registered_combos(client: &HotkeyClient) -> Vec<(HotkeyId, String)> {
    client
        .registered_combos()
        .into_iter()
        .map(|(id, combo)| (id, combo.as_str().to_owned()))
        .collect()
}

pub fn conflict_count(client: &HotkeyClient) -> usize {
    client.view().conflicts
}
