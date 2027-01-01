use std::cell::Cell;
use std::rc::Rc;

use crate::appstatus::Field;
use crate::completionprovider::LinkCompletionProvider;
use crate::inputvaluewatcher::InputPersistence;
use crate::models::Item;
use crate::repository::{ContentRepository, LinkRepository};
use crate::state::{FontSizeState, SelectedIdState};
use crate::store::ItemStore;
use crate::views::panels::{EditorWorkspace, Tile};
use comrak_gpui::{MarkdownPreview, parse_links};
use gpui::{
    App, AppContext, Context, Entity, ParentElement, Pixels, Render, SharedString, Styled,
    Subscription, Window, canvas, div, point, px,
};
use gpui_component::input::{EditorState, InputEvent};
use uuid::Uuid;

pub struct EditorView {
    input_state: Entity<EditorState>,
    selected_id_state: Entity<SelectedIdState>,
    preview: Entity<MarkdownPreview>,
    scroll_sync: Rc<ScrollSync>,
    workspace: Entity<EditorWorkspace>,
    _selected_id_state_sub: Subscription,
    _input_state_sub: Subscription,
    _font_size_sub: Subscription,
}

impl EditorView {
    pub fn new(
        cx: &mut Context<Self>,
        window: &mut Window,
        selected_id_state: Entity<SelectedIdState>,
    ) -> Self {
        let input_state = cx.new(|cx| {
            EditorState::new(window, cx)
                .language("markdown")
                .searchable(true)
                // this is essential so the layout does not break
                // if the text is too long.
                .soft_wrap(true)
                .line_number(true)
                .vim()
        });
        input_state.update(cx, |input_state, _cx| {
            input_state.lsp_mut().completion_provider = Some(Rc::new(LinkCompletionProvider {}))
        });
        let _selected_id_state_sub = cx.observe_in(
            &selected_id_state,
            window,
            move |this, selected_id_state, window, cx| {
                let selected_id_maybe = selected_id_state.read(cx).selected_id;
                let content = selected_id_maybe
                    .and_then(|selected_id| Self::get_item_for_selected_id(cx, selected_id))
                    .map(|item| item.content)
                    .unwrap_or_else(|| "".into());
                this.input_state.update(cx, |input_state, cx| {
                    input_state.set_value(content.clone(), window, cx);
                    input_state.set_scroll_offset(point(px(0.), px(0.)), cx);
                });
                this.preview
                    .update(cx, |preview, cx| preview.replace_source(content, cx));
                this.scroll_sync.reset();
            },
        );
        let _input_state_sub = cx.subscribe_in(
            &input_state,
            window,
            move |view, input_state, event: &InputEvent, _window, cx| {
                if let InputEvent::Change = event {
                    let new_content = input_state.read(cx).value();
                    view.preview.update(cx, |preview, cx| {
                        preview.set_source(new_content.clone(), cx)
                    });
                    let Some(selected_id) = view.selected_id_state.read(cx).selected_id else {
                        return;
                    };
                    let store = ItemStore::get_mut(cx);
                    if let Some(item) = store.items.get_mut(&selected_id) {
                        item.content = new_content.clone();
                    }
                    let targets: Vec<Uuid> = parse_links(new_content.as_str())
                        .iter()
                        .filter_map(|link| {
                            link.strip_prefix("oden://item/")
                                .and_then(|id| Uuid::parse_str(id).ok())
                        })
                        .collect();
                    store.sync_links(selected_id, targets.clone());
                    let needs_new_receiver = match store.item_content_tx.get(&selected_id) {
                        Some(tx) => tx.send(new_content.clone()).is_err(),
                        None => true,
                    };
                    if needs_new_receiver {
                        let content_repository = cx.global::<ContentRepository>().0.clone();
                        let link_repository = cx.global::<LinkRepository>().0.clone();
                        InputPersistence::spawn(
                            cx,
                            selected_id,
                            new_content,
                            Field::Content,
                            move |content: SharedString| {
                                let content_repository = content_repository.clone();
                                let link_repository = link_repository.clone();

                                Box::pin(async move {
                                    content_repository
                                        .update_content(selected_id, content.to_string())
                                        .await?;
                                    let targets: Vec<Uuid> = parse_links(content.as_str())
                                        .iter()
                                        .filter_map(|link| {
                                            link.strip_prefix("oden://item/")
                                                .and_then(|id| Uuid::parse_str(id).ok())
                                        })
                                        .collect();
                                    link_repository.sync_links(selected_id, targets).await?;
                                    Ok(())
                                })
                            },
                        );
                    }
                }
            },
        );
        let preview = cx.new(|cx| {
            let mut preview = MarkdownPreview::new(
                {
                    let selected_id_state = selected_id_state.clone();
                    move |href, cx, _window| open_link(href, &selected_id_state, cx)
                },
                cx,
            );
            preview.set_scale(FontSizeState::get(cx).scale(), cx);
            preview
        });
        let _font_size_sub = cx.observe_global::<FontSizeState>(|view, cx| {
            let scale = FontSizeState::get(cx).scale();
            view.preview
                .update(cx, |preview, cx| preview.set_scale(scale, cx));
        });
        let workspace =
            cx.new(|cx| EditorWorkspace::new(input_state.clone(), preview.clone(), window, cx));
        EditorView {
            workspace,
            input_state,
            selected_id_state,
            preview,
            scroll_sync: Rc::new(ScrollSync::default()),
            _input_state_sub,
            _selected_id_state_sub,
            _font_size_sub,
        }
    }

    pub(crate) fn focus_input(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.input_state
            .update(cx, |input_state, cx| input_state.focus(window, cx));
    }

    pub(crate) fn toggle_zoom(&mut self, tile: Tile, window: &mut Window, cx: &mut Context<Self>) {
        self.workspace
            .update(cx, |workspace, cx| workspace.toggle_zoom(tile, window, cx));
    }

    fn get_item_for_selected_id(cx: &mut Context<Self>, selected_id: Uuid) -> Option<Item> {
        ItemStore::get(cx).items().get(&selected_id).cloned()
    }
}

fn open_link(href: &str, selected_id_state: &Entity<SelectedIdState>, cx: &mut App) {
    let Some(id) = href.strip_prefix("oden://item/") else {
        cx.open_url(href);
        return;
    };
    if let Ok(selected_id) = Uuid::parse_str(id) {
        selected_id_state.update(cx, |state, cx| {
            if state.selected_id != Some(selected_id) {
                state.selected_id = Some(selected_id);
                cx.notify();
            }
        });
    }
}

#[derive(Default)]
struct ScrollSync {
    editor_offset: Cell<Pixels>,
    preview_offset: Cell<Pixels>,
    editor_max: Cell<Pixels>,
    preview_max: Cell<Pixels>,
    editor_written: Cell<bool>,
    preview_written: Cell<bool>,
}

impl ScrollSync {
    fn reset(&self) {
        self.editor_offset.set(px(0.));
        self.preview_offset.set(px(0.));
        self.editor_max.set(px(0.));
        self.preview_max.set(px(0.));
        self.editor_written.set(false);
        self.preview_written.set(false);
    }
}

const SCROLL_TOLERANCE: Pixels = px(0.5);

fn moved(current: Pixels, last_seen: Pixels) -> bool {
    (current - last_seen).abs() > SCROLL_TOLERANCE
}

fn scroll_fraction(offset: Pixels, max: Pixels) -> f32 {
    if max > px(0.) {
        (offset / max).clamp(0., 1.)
    } else {
        0.
    }
}

fn sync_scroll(
    input_state: &Entity<EditorState>,
    preview: &Entity<MarkdownPreview>,
    scroll_sync: &ScrollSync,
    cx: &mut App,
) {
    let editor = input_state.read(cx);
    let editor_offset = -editor.scroll_offset().y;
    let editor_max = editor.max_scroll_offset().y;
    let list_state = preview.read(cx).list_state().clone();
    let preview_offset = -list_state.scroll_px_offset_for_scrollbar().y;
    let preview_max = list_state.max_offset_for_scrollbar().y;
    if scroll_sync.editor_written.take() {
        scroll_sync.editor_offset.set(editor_offset);
    }
    if scroll_sync.preview_written.take() {
        scroll_sync.preview_offset.set(preview_offset);
    }
    let editor_moved = moved(editor_offset, scroll_sync.editor_offset.get());
    let preview_moved = moved(preview_offset, scroll_sync.preview_offset.get());
    let layout_changed = moved(editor_max, scroll_sync.editor_max.get())
        || moved(preview_max, scroll_sync.preview_max.get());
    scroll_sync.editor_max.set(editor_max);
    scroll_sync.preview_max.set(preview_max);
    if editor_moved || layout_changed {
        let target = preview_max * scroll_fraction(editor_offset, editor_max);
        list_state.set_offset_from_scrollbar(point(px(0.), -target));
        scroll_sync.editor_offset.set(editor_offset);
        scroll_sync.preview_written.set(true);
        preview.update(cx, |_, cx| cx.notify());
    } else if preview_moved {
        let target = editor_max * scroll_fraction(preview_offset, preview_max);
        scroll_sync.preview_offset.set(preview_offset);
        scroll_sync.editor_written.set(true);
        input_state.update(cx, |input_state, cx| {
            let current = input_state.scroll_offset();
            input_state.set_scroll_offset(point(current.x, -target), cx);
        });
    }
}

impl Render for EditorView {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl gpui::IntoElement {
        let input_state = self.input_state.clone();
        let preview = self.preview.clone();
        let scroll_sync = self.scroll_sync.clone();
        div()
            .relative()
            .size_full()
            .p_1()
            .overflow_hidden()
            .child(self.workspace.clone())
            .child(
                canvas(
                    |_, _, _| {},
                    move |_, _, _window, cx| sync_scroll(&input_state, &preview, &scroll_sync, cx),
                )
                .absolute()
                .top_0()
                .left_0()
                .size_full(),
            )
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::Duration;

    use crate::actions::{SelectItem, ToggleEditorZoom, TogglePreviewZoom};
    use crate::repository::ItemRepository;
    use crate::store::ItemStore;
    use crate::testutils::setup;
    use async_trait::async_trait;
    use gpui::{EntityInputHandler, Focusable, point, px};
    use oden_core::entities::item;
    use oden_core::errors::UpdateItemError;
    use oden_core::repository::{ItemRepositoryTrait, TitleRepositoryTrait};
    use sea_orm::DbErr;
    use uuid::Uuid;

    struct MockItemRepository;

    #[async_trait]
    impl ItemRepositoryTrait for MockItemRepository {
        async fn find_all(&self) -> Result<Vec<item::Model>, DbErr> {
            Ok(vec![])
        }

        async fn create_item(&self) -> Result<item::Model, DbErr> {
            Err(DbErr::Custom("not used in this test".into()))
        }
    }

    #[async_trait]
    impl TitleRepositoryTrait for MockItemRepository {
        async fn update_title(&self, _id: Uuid, _title: String) -> Result<(), UpdateItemError> {
            Ok(())
        }
    }

    #[gpui::test]
    fn test_editor_updates_on_select(cx: &mut gpui::TestAppContext) {
        let (window, _app_mode_state, _selected_id_state) = setup(cx);
        cx.update(|cx| {
            let repository = Arc::new(MockItemRepository);
            cx.set_global(ItemRepository(repository));
        });
        let selected_id = cx.update(|cx| {
            ItemStore::get(cx)
                .items()
                .keys()
                .next()
                .copied()
                .expect("store should have at least one item in this test")
        });
        window
            .update(cx, |root, window, cx| {
                root.focus.focus(window, cx);
                window.dispatch_action(Box::new(SelectItem { selected_id }), cx);
            })
            .unwrap();
        let editor_text = window
            .update(cx, |root, _window, cx| {
                root.list_view
                    .read(cx)
                    .editor()
                    .read(cx)
                    .input_state
                    .read(cx)
                    .value()
            })
            .unwrap();
        let expected_content = cx.update(|cx| {
            ItemStore::get(cx)
                .items()
                .get(&selected_id)
                .unwrap()
                .content
                .clone()
        });
        assert!(editor_text == expected_content)
    }

    fn select_item_with_content(
        cx: &mut gpui::TestAppContext,
        content: String,
    ) -> gpui::WindowHandle<crate::root::AppRoot> {
        let (window, _app_mode_state, _selected_id_state) = setup(cx);
        cx.update(|cx| cx.set_global(ItemRepository(Arc::new(MockItemRepository))));
        let selected_id = cx.update(|cx| {
            let store = ItemStore::get_mut(cx);
            let (selected_id, item) = store
                .items
                .iter_mut()
                .next()
                .expect("store should have at least one item in this test");
            item.content = content.into();
            *selected_id
        });
        window
            .update(cx, |root, window, cx| {
                root.focus.focus(window, cx);
                window.dispatch_action(Box::new(SelectItem { selected_id }), cx);
            })
            .unwrap();
        cx.run_until_parked();
        settle(cx, &window);
        window
    }

    fn type_content(
        cx: &mut gpui::TestAppContext,
        window: &gpui::WindowHandle<crate::root::AppRoot>,
        content: String,
    ) {
        window
            .update(cx, |root, window, cx| {
                root.list_view.read(cx).editor().update(cx, |editor, cx| {
                    editor.input_state.update(cx, |input_state, cx| {
                        let length = input_state.value().encode_utf16().count();
                        input_state.replace_text_in_range(Some(0..length), &content, window, cx);
                    });
                });
            })
            .unwrap();
        cx.executor().advance_clock(Duration::from_millis(100));
        cx.run_until_parked();
        settle(cx, window);
    }

    fn draw(cx: &mut gpui::TestAppContext, window: &gpui::WindowHandle<crate::root::AppRoot>) {
        gpui::AppContext::update_window(cx, (*window).into(), |_root, window, cx| {
            window.draw(cx).clear(cx);
        })
        .unwrap();
    }

    fn settle(cx: &mut gpui::TestAppContext, window: &gpui::WindowHandle<crate::root::AppRoot>) {
        for _ in 0..5 {
            draw(cx, window);
            cx.run_until_parked();
        }
    }

    fn paragraphs() -> String {
        (0..200)
            .map(|index| format!("paragraph {index}\n"))
            .collect::<Vec<_>>()
            .join("\n")
    }

    fn scroll_editor(
        cx: &mut gpui::TestAppContext,
        window: &gpui::WindowHandle<crate::root::AppRoot>,
        fraction: f32,
    ) {
        window
            .update(cx, |root, _window, cx| {
                root.list_view.read(cx).editor().update(cx, |editor, cx| {
                    editor.input_state.update(cx, |input_state, cx| {
                        let target = input_state.max_scroll_offset().y * fraction;
                        input_state.set_scroll_offset(point(px(0.), -target), cx);
                    });
                });
            })
            .unwrap();
        settle(cx, window);
    }

    fn scroll_fractions(
        cx: &mut gpui::TestAppContext,
        window: &gpui::WindowHandle<crate::root::AppRoot>,
    ) -> (f32, f32) {
        window
            .update(cx, |root, _window, cx| {
                let editor = root.list_view.read(cx).editor().read(cx);
                let input_state = editor.input_state.read(cx);
                let editor_fraction =
                    -input_state.scroll_offset().y / input_state.max_scroll_offset().y;
                let list_state = editor.preview.read(cx).list_state();
                let preview_fraction = -list_state.scroll_px_offset_for_scrollbar().y
                    / list_state.max_offset_for_scrollbar().y;
                (editor_fraction, preview_fraction)
            })
            .unwrap()
    }

    #[gpui::test]
    fn test_typing_updates_the_preview(cx: &mut gpui::TestAppContext) {
        let (window, _app_mode_state, _selected_id_state) = setup(cx);
        type_content(cx, &window, "# Title\n\nbody".into());
        type_content(cx, &window, "# Title\n\nbody\n\n- item".into());
        let (source, block_count) = window
            .update(cx, |root, _window, cx| {
                let editor = root.list_view.read(cx).editor().read(cx);
                let preview = editor.preview.read(cx);
                (preview.source().clone(), preview.list_state().item_count())
            })
            .unwrap();
        assert_eq!(source.as_ref(), "# Title\n\nbody\n\n- item");
        assert_eq!(block_count, 3);
    }

    #[gpui::test]
    fn test_preview_follows_editor_scroll_fraction(cx: &mut gpui::TestAppContext) {
        let window = select_item_with_content(cx, paragraphs());
        scroll_editor(cx, &window, 0.5);
        let (editor_fraction, preview_fraction) = scroll_fractions(cx, &window);
        assert!(
            (editor_fraction - 0.5).abs() < 0.01,
            "editor should be halfway, it is at {editor_fraction}"
        );
        assert!(
            (editor_fraction - preview_fraction).abs() < 0.01,
            "editor at {editor_fraction}, preview at {preview_fraction}"
        );

        scroll_editor(cx, &window, 1.);
        let scrolled_to_end = window
            .update(cx, |root, _window, cx| {
                let editor = root.list_view.read(cx).editor().read(cx);
                editor.preview.read(cx).list_state().is_scrolled_to_end()
            })
            .unwrap();
        assert_eq!(
            scrolled_to_end,
            Some(true),
            "both panes should reach their end together"
        );
    }

    #[gpui::test]
    fn test_editor_follows_preview_scroll_fraction(cx: &mut gpui::TestAppContext) {
        let window = select_item_with_content(cx, paragraphs());
        window
            .update(cx, |root, _window, cx| {
                let preview = root.list_view.read(cx).editor().read(cx).preview.clone();
                preview.update(cx, |preview, cx| {
                    let list_state = preview.list_state();
                    let target = list_state.max_offset_for_scrollbar().y * 0.5;
                    list_state.set_offset_from_scrollbar(point(px(0.), -target));
                    cx.notify();
                });
            })
            .unwrap();
        settle(cx, &window);
        let (editor_fraction, preview_fraction) = scroll_fractions(cx, &window);
        assert!(
            (preview_fraction - 0.5).abs() < 0.01,
            "preview must not be pushed back by the echo, it is at {preview_fraction}"
        );
        assert!(
            (editor_fraction - preview_fraction).abs() < 0.01,
            "editor at {editor_fraction}, preview at {preview_fraction}"
        );
    }

    #[gpui::test]
    fn test_selecting_another_item_resets_both_panes(cx: &mut gpui::TestAppContext) {
        let window = select_item_with_content(cx, paragraphs());
        scroll_editor(cx, &window, 0.5);
        let current_id = window
            .update(cx, |root, _window, cx| {
                root.list_view
                    .read(cx)
                    .editor()
                    .read(cx)
                    .selected_id_state
                    .read(cx)
                    .selected_id
            })
            .unwrap();
        let other_id = cx.update(|cx| {
            *ItemStore::get(cx)
                .items()
                .keys()
                .find(|id| Some(**id) != current_id)
                .expect("store should have at least two items in this test")
        });
        window
            .update(cx, |_root, window, cx| {
                window.dispatch_action(
                    Box::new(SelectItem {
                        selected_id: other_id,
                    }),
                    cx,
                );
            })
            .unwrap();
        settle(cx, &window);
        let (editor_offset, preview_offset) = window
            .update(cx, |root, _window, cx| {
                let editor = root.list_view.read(cx).editor().read(cx);
                (
                    editor.input_state.read(cx).scroll_offset().y,
                    editor.preview.read(cx).list_state().logical_scroll_top(),
                )
            })
            .unwrap();
        assert_eq!(editor_offset, px(0.));
        assert_eq!(preview_offset.item_ix, 0);
        assert_eq!(preview_offset.offset_in_item, px(0.));
    }

    fn click(cx: &mut gpui::VisualTestContext, selector: &'static str) {
        let bounds = cx
            .debug_bounds(selector)
            .unwrap_or_else(|| panic!("{selector} should be on screen"));
        cx.simulate_click(bounds.center(), gpui::Modifiers::default());
        cx.run_until_parked();
        cx.executor().advance_clock(Duration::from_secs(1));
        cx.run_until_parked();
    }

    #[gpui::test]
    fn test_clicking_zoom_buttons_zooms_each_panel_in_and_out(cx: &mut gpui::TestAppContext) {
        let window = select_item_with_content(cx, "# Title".to_string());
        let cx = &mut gpui::VisualTestContext::from_window(window.into(), cx);
        for zoom_in in ["zoom-in-editor", "zoom-in-preview"] {
            click(cx, zoom_in);
            assert!(cx.debug_bounds("zoom-out").is_some());
            click(cx, "zoom-out");
            assert!(cx.debug_bounds("zoom-out").is_none());
        }
    }

    #[gpui::test]
    fn test_shortcuts_toggle_each_panel_zoom_without_editing_the_note(
        cx: &mut gpui::TestAppContext,
    ) {
        let window = select_item_with_content(cx, "# Title".to_string());
        cx.update(|cx| {
            cx.bind_keys([
                gpui::KeyBinding::new("cmd-shift-e", ToggleEditorZoom, Some("ROOT || LIST")),
                gpui::KeyBinding::new("cmd-shift-v", TogglePreviewZoom, Some("ROOT || LIST")),
            ])
        });
        let input_state = window
            .update(cx, |root, _window, cx| {
                root.list_view
                    .read(cx)
                    .editor()
                    .read(cx)
                    .input_state
                    .clone()
            })
            .expect("window should be open");
        window
            .update(cx, |_root, window, cx| {
                input_state.update(cx, |input, cx| input.focus(window, cx));
            })
            .expect("window should be open");
        let cx = &mut gpui::VisualTestContext::from_window(window.into(), cx);
        cx.run_until_parked();
        for (keystroke, zoomed, editor_focused) in [
            ("cmd-shift-e", true, true),
            ("cmd-shift-e", false, true),
            ("cmd-shift-v", true, false),
            ("cmd-shift-v", false, false),
            ("cmd-shift-v", true, false),
            ("cmd-shift-e", true, true),
            ("cmd-shift-e", false, true),
        ] {
            cx.simulate_keystrokes(keystroke);
            cx.run_until_parked();
            cx.executor().advance_clock(Duration::from_secs(1));
            cx.run_until_parked();
            assert_eq!(cx.debug_bounds("zoom-out").is_some(), zoomed);
            let focused = cx.update(|window, cx| {
                input_state
                    .read(cx)
                    .focus_handle(cx)
                    .contains_focused(window, cx)
            });
            assert_eq!(focused, editor_focused);
        }
        assert_eq!(cx.read(|cx| input_state.read(cx).value()), "# Title");
    }
}
