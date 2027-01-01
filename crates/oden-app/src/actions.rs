use gpui::Action;
use gpui::actions;
use uuid::Uuid;

actions!(
    iconRail,
    [ListMode, SearchMode, GraphMode, Settings, IssueLogs]
);
actions!(listMode, [NewItem, DeleteItem]);
actions!(
    root,
    [
        ToggleList,
        ToggleFocusMode,
        IncreaseFontSize,
        DecreaseFontSize,
        ResetFontSize,
        ToggleEditorZoom,
        TogglePreviewZoom
    ]
);

#[derive(Clone, PartialEq, serde::Deserialize, schemars::JsonSchema, Action)]
#[action(namespace=listView)]
pub struct SelectItem {
    pub selected_id: Uuid,
}
