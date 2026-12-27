use forge_types::LiveSlot;
use std::sync::Arc;

use async_trait::async_trait;

use crate::client::VTubeClient;
use crate::error::VTubeError;
use crate::sink::{
    CurrentModel, ExpressionList, HotkeyList, ItemList, ItemLoad, ItemMove, ItemPin, LoadedItem,
    ModelMove, ModelTint, ParameterList, VTubeSink,
};

pub struct SwitchableVTubeSink {
    live: LiveSlot<VTubeClient>,
}

impl SwitchableVTubeSink {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            live: LiveSlot::new(),
        })
    }

    pub fn install(&self, client: Arc<VTubeClient>) {
        self.live.install(client);
    }

    pub fn clear(&self) {
        self.live.take();
    }

    fn get(&self) -> Result<Arc<VTubeClient>, VTubeError> {
        self.live.current().ok_or(VTubeError::NotConnected)
    }
}

impl Default for SwitchableVTubeSink {
    fn default() -> Self {
        Self {
            live: LiveSlot::new(),
        }
    }
}

#[async_trait]
impl VTubeSink for SwitchableVTubeSink {
    async fn trigger_hotkey(&self, hotkey_id: &str) -> Result<(), VTubeError> {
        let client = self.get()?;
        client.trigger_hotkey(hotkey_id).await
    }

    async fn set_expression(&self, expression_file: &str, active: bool) -> Result<(), VTubeError> {
        let client = self.get()?;
        client.set_expression(expression_file, active).await
    }

    async fn set_param(&self, param_id: &str, value: f64) -> Result<(), VTubeError> {
        let client = self.get()?;
        client.set_param(param_id, value).await
    }

    async fn load_model(&self, model_id: &str) -> Result<(), VTubeError> {
        let client = self.get()?;
        client.load_model(model_id).await
    }

    async fn deactivate_all_expressions(&self) -> Result<(), VTubeError> {
        let client = self.get()?;
        client.deactivate_all_expressions().await
    }

    async fn move_model(&self, request: &ModelMove) -> Result<(), VTubeError> {
        let client = self.get()?;
        client.move_model(request).await
    }

    async fn move_item(&self, request: &ItemMove<'_>) -> Result<(), VTubeError> {
        let client = self.get()?;
        client.move_item(request).await
    }

    async fn get_current_model(&self) -> Result<CurrentModel, VTubeError> {
        let client = self.get()?;
        client.get_current_model().await
    }

    async fn get_hotkeys(&self) -> Result<HotkeyList, VTubeError> {
        let client = self.get()?;
        client.get_hotkeys().await
    }

    async fn get_expressions(&self) -> Result<ExpressionList, VTubeError> {
        let client = self.get()?;
        client.get_expressions().await
    }

    async fn get_parameters(&self) -> Result<ParameterList, VTubeError> {
        let client = self.get()?;
        client.get_parameters().await
    }

    async fn get_items(&self) -> Result<ItemList, VTubeError> {
        let client = self.get()?;
        client.get_items().await
    }

    async fn pin_item(&self, request: &ItemPin<'_>) -> Result<(), VTubeError> {
        let client = self.get()?;
        client.pin_item(request).await
    }

    async fn load_item(&self, request: &ItemLoad<'_>) -> Result<LoadedItem, VTubeError> {
        let client = self.get()?;
        client.load_item(request).await
    }

    async fn unload_all_items(&self) -> Result<(), VTubeError> {
        let client = self.get()?;
        client.unload_all_items().await
    }

    async fn tint_all_art_meshes(&self, request: &ModelTint) -> Result<(), VTubeError> {
        let client = self.get()?;
        client.tint_all_art_meshes(request).await
    }

    async fn set_physics_override(
        &self,
        strength: f64,
        override_seconds: f64,
    ) -> Result<(), VTubeError> {
        let client = self.get()?;
        client
            .set_physics_override(strength, override_seconds)
            .await
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    enum Call {
        TriggerHotkey,
        SetExpression,
        SetParam,
        LoadModel,
        DeactivateAllExpressions,
        MoveModel,
    }

    async fn invoke(sink: &SwitchableVTubeSink, call: Call) -> Result<(), VTubeError> {
        match call {
            Call::TriggerHotkey => sink.trigger_hotkey("hk").await,
            Call::SetExpression => sink.set_expression("file.exp3.json", true).await,
            Call::SetParam => sink.set_param("ParamAngleX", 0.5).await,
            Call::LoadModel => sink.load_model("model").await,
            Call::DeactivateAllExpressions => sink.deactivate_all_expressions().await,
            Call::MoveModel => {
                sink.move_model(&ModelMove {
                    x: Some(0.0),
                    y: None,
                    rotation: None,
                    size: None,
                    time_in_seconds: 0.5,
                })
                .await
            }
        }
    }

    #[rstest]
    #[case::trigger_hotkey(Call::TriggerHotkey)]
    #[case::set_expression(Call::SetExpression)]
    #[case::set_param(Call::SetParam)]
    #[case::load_model(Call::LoadModel)]
    #[case::deactivate_all_expressions(Call::DeactivateAllExpressions)]
    #[case::move_model(Call::MoveModel)]
    #[tokio::test]
    async fn returns_not_connected_when_empty(#[case] call: Call) {
        let sink = SwitchableVTubeSink::new();

        assert!(matches!(
            invoke(&sink, call).await,
            Err(VTubeError::NotConnected)
        ));
    }
}
