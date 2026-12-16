use gpui::{AppContext, Entity, TestAppContext, WindowHandle, WindowOptions};

use crate::persistence::PersistencePerNote;
use crate::root::AppRoot;
use crate::state::{AppMode, SelectedIdState};
use crate::store::ItemStore;

pub fn setup(
    cx: &mut TestAppContext,
) -> (
    WindowHandle<AppRoot>,
    gpui::Entity<AppMode>,
    gpui::Entity<SelectedIdState>,
) {
    let (window, app_mode_state, selected_id_state) = cx.update(|cx| {
        gpui_component::init(cx);
        ItemStore::mock_store(cx);
        PersistencePerNote::init(cx);
        crate::appstatus::AppStatus::init(cx);
        crate::state::FontSizeState::init(cx);
        let window = cx
            .open_window(WindowOptions::default(), |window, cx| {
                let selected_id_state: Entity<SelectedIdState> =
                    cx.new(|_| SelectedIdState::init());
                let app_mode_state: Entity<AppMode> = cx.new(|_| AppMode::List);
                cx.new(|cx| AppRoot::new(app_mode_state, selected_id_state, window, cx))
            })
            .unwrap();
        let app_mode_state = window.root(cx).unwrap().read(cx).app_mode.clone();
        let selected_id_state = window.root(cx).unwrap().read(cx).selected_id_state.clone();
        (window, app_mode_state, selected_id_state)
    });
    (window, app_mode_state, selected_id_state)
}
