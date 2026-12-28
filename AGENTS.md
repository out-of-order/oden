# AGENTS Instructions

## Rust Coding Instructions
- Stay consistent with the codebase existing style.

- Do not use comments which summarize code.

- Implement functionality in existing files instead of creating new ones (except when its a new logical component).

- Avoid using `unwrap()`, or silently discarding errors with `let _`. Instead, always handle error cases by either propagating the error with `?`, or pattern matching: `match`, `if let Err(e) = ...`.

- Use full variable names instead of one letter names.

- Avoid adding external dependencies or changing `Cargo.toml` unless you get user's approval.

- Prefer unique ownership and borrowing over `Rc` and `Arc` for managing memory. (**Exception: Use `Rc` and `Arc` when the alternative ownership and borrowing structure would be unreasonably complex to write, understand, or maintain. This is a judgment call to be discussed during code review.**)

- Prefer borrowing instead of deep copying with `.clone()`. Except when the borrowing relationships become too complex.

- Prefer method signatures which provide the most flexibility: (`&str` instead of `&String`, `&T` instead of `&Box<T>`).


## Project Overview
Oden is a knowledge base app for developers. It allows developers to store three kind of items:

- Markdown Notes
- Code Snippets
- Commands

It provides three modes to navigate your items: 
- List Mode (A basic list which lists all your items).
- Search Mode (Term Based Search which spans all your items)
- Graph Mode (Force Directed Graph Layout to visualize links between notes)

It uses a fork of `gpui-kit` (formerly known as `gpui-component`) and `gpui` for the UI, and an sqlite database stored as a file on disk for data storage (with `sea_orm` as the object relational mapper).

## Gpui & Gpui-Component - Related Instructions
- Use ready-to-go components from `gpui-component` instead of `gpui-base` except when customization is a must. (Example: the `titlebar` input).

- A view is a struct which declares child entities `Entity<T>`. These child entities are handles to state, or other ui elements (elements which implement `Render`). Prefer declaring the state the view needs as a struct field, which is passed from the parent view at the moment of initialization. Only use `global` if that state is used by many views in many places and the tree structure is too complex to clone it and pass it around.

- Make sure the gpui related methods you are using are not deprecated.

- Never do expensive work in `render`, `request_layout`, `prepaint` or `paint`. They can run every frame: cursor blink, hover, scrolling, or any `notify` in an ancestor view re-renders a view that is not cached. The markdown preview used to reparse, re-highlight and rebuild the whole note on every frame this way. 
- Never allocate or clone large data (whole documents, `String`s of the note) per frame; share it with `SharedString`/`Arc`/`Rc`.

- Batch parameter changes that invalidate the same expensive cache: compute all the new values first, then apply them in a single update. Zooming used to rewrap the whole editor twice per step because the font size and the wrap width (the gutter grows with the font) were applied one after the other.

- Never measure text by re-shaping prefixes or substrings in a loop. Shape the line once and read glyph positions from the layout (`x_for_index`, glyph `position.x`). Wrapping used to shape 15 to 20 prefixes per visual row through exponential and binary search.

- Cull before computing, not after. Skip off-screen items before the expensive step (shaping, tessellation), not only at paint time. The graph view used to shape every label in the database in `render`, then paint only the few on screen.

- A cache keyed on a value that changes every frame is not a cache. Quantize continuous keys in steps the user cannot perceive (for example 6% font size steps while zooming), and keep values that change every frame (opacity, animation progress) out of the key: fade a whole layer with `.opacity()` instead of reshaping text with a new color.

- Prefer few, cheap primitives for large scenes: one `Path` for many segments instead of one path each, and `paint_quad` (with `corner_radii`) instead of a `Path` for circles. Every `Path` is tessellated on the CPU; the graph view spent most of its frame tessellating thousands of them.

- An `absolute()` overlay needs explicit insets (`top_0().left_0()`). Without them taffy places it at its static position, after its siblings, not on top of them. The graph labels were drawn below the canvas and only showed along its bottom edge.

## Harness
- Avoid adding unit tests which test already validated behaviour (do not test behaviour of external libraries)
- Prefer few `gpui-kit` integration tests which test components interaction with each other instead of many isolated unit tests.
- Make sure `cargo clippy` passes without warnings.
- Confirm performance hotspots with a profile of the release build (for example `samply`) before optimizing. Tests use `NoopTextSystem`, so text shaping looks free there while it can dominate on the real platform.
- CI builds with `RUSTFLAGS="-D warnings"`, so any warning (dead code, unused fields/imports) fails the build. Before finishing, run `RUSTFLAGS="-D warnings" cargo clippy --all-targets --all-features` and `RUSTFLAGS="-D warnings" cargo test`.
- Never leave unused fields, functions or imports behind (for example fields kept "for later" or only read by tests). Remove them, and do not silence the warning with `#[allow(dead_code)]`.
- Never commit `[patch]` sections or `path` dependencies pointing outside the repository (for example `../gpui-component`). CI cannot resolve them. Local-only overrides must not be committed.
