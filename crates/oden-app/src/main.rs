use std::sync::Arc;
use std::{borrow::Cow, path::PathBuf};

use anyhow::anyhow;
use gpui::{
    App, AppContext, AssetSource, Entity, KeyBinding, Result, SharedString, Size, WindowOptions, px,
};
use gpui_component::input::{
    AutoClosingPair, SyntaxContext, language_config::LanguageConfig, set_language_config,
};
use gpui_component::{Root, Theme, ThemeRegistry, TitleBar};
use rust_embed::RustEmbed;

#[derive(RustEmbed)]
#[folder = "./assets"]
#[include = "icons/**/*.svg"]
pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        if path.is_empty() {
            return Ok(None);
        }
        Self::get(path)
            .map(|f| Some(f.data))
            .ok_or_else(|| anyhow!("could not find asset at path \"{path}\""))
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        Ok(Self::iter()
            .filter_map(|p| p.starts_with(path).then(|| p.into()))
            .collect())
    }
}

use crate::actions::{
    DecreaseFontSize, DeleteItem, IncreaseFontSize, ResetFontSize, ToggleEditorZoom,
    ToggleFocusMode, ToggleList, TogglePreviewZoom,
};
use crate::appstatus::AppStatus;
use crate::persistence::PersistencePerNote;
use crate::repository::{
    ContentRepository, DeleteItemRepository, ItemRepository, LinkRepository, TagsRepository,
    TitleRepository,
};
use crate::state::{AppMode, FontSizeState, SelectedIdState};
use crate::{root::AppRoot, store::ItemStore};
use oden_core::db::setup_database;

mod actions;
mod appstatus;
mod completionprovider;
#[cfg(any(test, debug_assertions))]
mod fixtures;
mod icons;
mod inputvaluewatcher;
mod models;
mod persistence;
mod repository;
mod root;
mod state;
mod store;
#[cfg(test)]
mod testutils;
mod views;
#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let db = setup_database().await?;
    gpui_platform::application()
        .with_assets(Assets)
        .run(|cx: &mut App| {
            let _ = cx.text_system().add_fonts(vec![Cow::Borrowed(
                include_bytes!("../assets/JetBrainsMonoNerdFont-Regular.ttf").as_slice(),
            )]);
            cx.bind_keys([
                KeyBinding::new("cmd-backspace", DeleteItem, Some("LIST")),
                KeyBinding::new("cmd-b", ToggleList, Some("ROOT || LIST")),
                KeyBinding::new("cmd-shift-d", ToggleFocusMode, Some("ROOT || LIST")),
                KeyBinding::new("cmd-+", IncreaseFontSize, Some("ROOT || LIST")),
                KeyBinding::new("cmd-=", IncreaseFontSize, Some("ROOT || LIST")),
                KeyBinding::new("cmd--", DecreaseFontSize, Some("ROOT || LIST")),
                KeyBinding::new("cmd-0", ResetFontSize, Some("ROOT || LIST")),
                KeyBinding::new("cmd-shift-e", ToggleEditorZoom, Some("ROOT || LIST")),
                KeyBinding::new("cmd-shift-v", TogglePreviewZoom, Some("ROOT || LIST")),
            ]);
            gpui_component::init(cx);
            setup_markdown_language_config(cx);
            AppStatus::init(cx);
            FontSizeState::init(cx);
            PersistencePerNote::init(cx);
            setup_theme(cx);
            let window_options = WindowOptions {
                titlebar: Some(TitleBar::title_bar_options()),
                window_min_size: Some(Size {
                    width: px(696.0),
                    height: px(480.0),
                }),
                ..Default::default()
            };
            cx.spawn(async move |cx| {
                let repository = Arc::new(oden_core::repository::ItemRepository::new(db.clone()));
                let delete_item_repository =
                    Arc::new(oden_core::repository::DeleteItemRepository::new(db.clone()));
                let link_repository = Arc::new(oden_core::repository::LinkRepository::new(db));
                if let Err(err) = ItemStore::init(cx, &repository, link_repository.clone()).await {
                    eprintln!("failed to initialize ItemStore: {err:?}");
                    return;
                }
                ItemRepository::init(cx, ItemRepository(repository.clone()));
                ContentRepository::init(cx, ContentRepository(repository.clone()));
                TitleRepository::init(cx, TitleRepository(repository.clone()));
                TagsRepository::init(cx, TagsRepository(repository));
                LinkRepository::init(cx, LinkRepository(link_repository));
                DeleteItemRepository::init(cx, DeleteItemRepository(delete_item_repository));
                cx.open_window(window_options, |window, cx| {
                    let app_mode: Entity<AppMode> = cx.new(|_| AppMode::List);
                    let selected_id_state: Entity<SelectedIdState> =
                        cx.new(|_| SelectedIdState::init());
                    let view = cx.new(|cx| AppRoot::new(app_mode, selected_id_state, window, cx));
                    cx.new(|cx| Root::new(view, window, cx))
                })
                .unwrap();
            })
            .detach();
        });
    Ok(())
}

fn setup_markdown_language_config(cx: &mut App) {
    set_language_config(
        "markdown",
        LanguageConfig::default().auto_closing_pairs(
            [
                AutoClosingPair::new("(", ")"),
                AutoClosingPair::new("{", "}"),
                AutoClosingPair::new("\"", "\""),
                AutoClosingPair::new("'", "'"),
            ]
            .into_iter()
            .map(|p| p.not_in([SyntaxContext::String, SyntaxContext::Comment])),
        ),
        cx,
    );
}

fn setup_theme(cx: &mut App) {
    let theme_name = SharedString::from("Kanagawa Dragon");
    if let Err(err) = ThemeRegistry::watch_dir(PathBuf::from("./themes"), cx, move |cx| {
        if let Some(theme) = ThemeRegistry::global(cx).themes().get(&theme_name).cloned() {
            Theme::global_mut(cx).apply_config(&theme);
        }
    }) {
        println!("there was an error loading the theme {:?}", err)
    }
}
