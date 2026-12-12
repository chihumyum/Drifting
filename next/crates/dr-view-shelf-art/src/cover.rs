//! A book's cover on the shelf (the 0.1 client's `BookCover` and
//! `lib/shelf-cover/covers.ts`): 126 × 226, in the style the shelf's button
//! last turned to. Drawn off the main thread the first time a book is shown
//! in a style and kept for the session (the least recently shown let go
//! past 240); until it lands the cover keeps what it showed, or is a plain
//! slip of paper. Sand is coloured when shown, in the storylines' colours
//! as sand lies on the desk (a card is only a line of glass), so a theme
//! change only re-colours it.

use std::{
    collections::{HashMap, VecDeque},
    rc::Rc,
    sync::Arc,
};

use dr_i18n::keys;
use dr_shell::strings::{t, tf};
use dr_ui::{
    Theme, components::IconButton, fonts::Role, sand::Icon, style::DrStyled as _,
    tokens::color::Rgb as UiRgb,
};
use dr_workspace::Workspace;
use gpui::{
    App, AppContext as _, ElementId, Entity, Global, IntoElement, ParentElement as _, RenderImage,
    RenderOnce, SharedString, Styled as _, WeakEntity, Window, div, img,
    prelude::FluentBuilder as _, px,
};

use crate::art::{
    self, CoverRequest, CoverStyle, Drawn, StorylineCover,
    book::{MAX_STORYLINES, cover_seed, is_latin, relative_words},
};
use crate::images;

/// The cover's size on the shelf.
pub const COVER_W: f32 = 126.0;
pub const COVER_H: f32 = 226.0;
const CACHE_LIMIT: usize = 240;

/// What a cover depends on: the book, the style, its length, where each
/// storyline runs and how heavily (words to a tenth of the book's mean, so
/// typing does not redraw it). Colours are drawn in, except sand's.
pub fn cover_key(id: &str, style: CoverStyle, request: &CoverRequest) -> String {
    let weights: String = relative_words(request.chapters, &request.words)
        .iter()
        .map(|w| ((w * 10.0).round() as u32).to_string())
        .collect::<Vec<_>>()
        .join(".");
    let lines: Vec<String> = request
        .storylines
        .iter()
        .map(|l| {
            let chapters: Vec<String> = l.chapters.iter().map(usize::to_string).collect();
            let color = if style == CoverStyle::Sand {
                ""
            } else {
                l.color.as_str()
            };
            format!("{color}{}", chapters.join("."))
        })
        .collect();
    format!(
        "{}|{id}|{}|{}|{}|{weights}",
        style.slug(),
        request.chapters,
        if request.latin { "l" } else { "h" },
        lines.join("/")
    )
}

/// A book's cover request from F3: the entries of its manuscript sequence
/// (`in_book` prose only) in reading order with their words, and its first six
/// live lanes in the author's order with the entries each carries. Run it off
/// the main thread.
pub fn cover_request(ws: &Workspace, book: &str, title: &str) -> CoverRequest {
    let empty = || CoverRequest {
        seed: cover_seed(book),
        chapters: 0,
        storylines: Vec::new(),
        words: Vec::new(),
        latin: is_latin(title),
    };
    let Ok(snapshot) = dr_shell::book::Book::load(ws, book) else {
        return empty();
    };
    let Some(v) = snapshot.v3() else {
        return empty();
    };
    if v.project.book.is_none() {
        return empty();
    }
    // The manuscript sequence: each entry with book prose, in order, and the
    // words of that prose.
    let mut chapters: Vec<&dr_workspace::commands::v3::types::Entry> = Vec::new();
    let mut words: Vec<u64> = Vec::new();
    for body in &v.manuscript {
        let count = ws
            .library()
            .doc_stats(&format!("body:{}/{}", body.entry, body.module))
            .ok()
            .flatten()
            .map_or(0, |s| s.words);
        if chapters.last().is_some_and(|c| c.id == body.entry) {
            if let Some(last) = words.last_mut() {
                *last += count;
            }
        } else if let Some(entry) = v.entry(&body.entry) {
            chapters.push(entry);
            words.push(count);
        }
    }
    let storylines = v
        .entries
        .iter()
        .filter(|e| v.is_lane(&e.id))
        .take(MAX_STORYLINES)
        .map(|lane| StorylineCover {
            color: v
                .appearance(&lane.id)
                .and_then(|a| a.color)
                .unwrap_or_default(),
            chapters: chapters
                .iter()
                .enumerate()
                .filter(|(_, e)| {
                    v.memberships
                        .iter()
                        .any(|m| m.host == lane.id && m.member == e.id)
                })
                .map(|(i, _)| i)
                .collect(),
        })
        .collect();
    CoverRequest {
        seed: cover_seed(book),
        chapters: chapters.len(),
        storylines,
        words,
        latin: is_latin(title),
    }
}

/// The covers drawn this session, and those being drawn with who waits.
#[derive(Default)]
struct Covers {
    drawn: HashMap<String, Arc<Drawn>>,
    order: VecDeque<String>,
    waiting: HashMap<String, Vec<WeakEntity<Shown>>>,
    /// Covers that could not be drawn: not tried again this session.
    failed: std::collections::HashSet<String>,
}

impl Global for Covers {}

impl Covers {
    fn get(&mut self, key: &str) -> Option<Arc<Drawn>> {
        let drawn = self.drawn.get(key)?.clone();
        // Shown again, so the last to be let go.
        if let Some(at) = self.order.iter().position(|k| k == key) {
            self.order.remove(at);
        }
        self.order.push_back(key.to_owned());
        Some(drawn)
    }

    fn put(&mut self, key: String, drawn: Arc<Drawn>) {
        self.order.push_back(key.clone());
        self.drawn.insert(key, drawn);
        while self.order.len() > CACHE_LIMIT {
            if let Some(oldest) = self.order.pop_front() {
                self.drawn.remove(&oldest);
            }
        }
    }
}

/// Whether the cover drawn for `key` is dark under the title (`None` until
/// it is drawn).
pub fn cover_is_dark(key: &str, cx: &App) -> Option<bool> {
    let drawn = cx.try_global::<Covers>()?.drawn.get(key)?;
    Some(matches!(**drawn, Drawn::Art { dark: true, .. }))
}

/// What one cover on screen shows.
#[derive(Default)]
pub struct Shown {
    /// The picture, for the cover it was made from and the theme.
    image: Option<(String, Arc<RenderImage>)>,
    dark: bool,
    art: bool,
}

/// Starts drawing `key` unless it is drawn or being drawn; `shown` hears
/// when it lands.
fn request(key: &str, style: CoverStyle, req: &CoverRequest, shown: &Entity<Shown>, cx: &mut App) {
    let covers = cx.default_global::<Covers>();
    if covers.drawn.contains_key(key) || covers.failed.contains(key) {
        return;
    }
    if let Some(list) = covers.waiting.get_mut(key) {
        if !list.iter().any(|w| w.entity_id() == shown.entity_id()) {
            list.push(shown.downgrade());
        }
        return;
    }
    covers
        .waiting
        .insert(key.to_owned(), vec![shown.downgrade()]);
    let (key, req) = (key.to_owned(), req.clone());
    // A cover that cannot be drawn leaves the book a plain slip of paper
    // (as in the 0.1 client), not the app down.
    let task = cx.background_spawn(async move {
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| art::draw(style, &req)))
    });
    cx.spawn(async move |cx| {
        let drawn = task.await;
        cx.update(|cx| {
            let covers = cx.default_global::<Covers>();
            let listeners = covers.waiting.remove(&key).unwrap_or_default();
            match drawn {
                Ok(drawn) => covers.put(key, Arc::new(drawn)),
                Err(_) => {
                    log::warn!("the cover {key} could not be drawn");
                    covers.failed.insert(key);
                    return;
                }
            }
            for shown in listeners.into_iter().filter_map(|w| w.upgrade()) {
                shown.update(cx, |_, cx| cx.notify());
            }
        });
    })
    .detach();
}

/// The picture for `drawn` in this theme: an art cover as it is, sand in
/// the storylines' colours (or the neutral ink) as sand lies on the desk.
fn picture(drawn: &Drawn, window: &Window, cx: &App) -> Arc<RenderImage> {
    let (w, h) = art::SIZE;
    match drawn {
        Drawn::Art { rgba, .. } => images::rgba(rgba, w, h),
        Drawn::Sand { masks, colors } => {
            let p = Theme::of(window, cx).palette;
            let layers: Vec<(&[f32], UiRgb)> = masks
                .iter()
                .zip(colors)
                .map(|(mask, color)| {
                    let c = match color {
                        Some([r, g, b]) => UiRgb::new(
                            f32::from(*r) / 255.0,
                            f32::from(*g) / 255.0,
                            f32::from(*b) / 255.0,
                        ),
                        // `.sand`'s own ink, as the 0.1 client left it.
                        None => p.ink(3),
                    };
                    (mask.as_slice(), p.sand_on(c, p.desk))
                })
                .collect();
            images::layered(&layers, w, h, p.pigment)
        }
    }
}

/// How far an art cover lies in the shade in the dark appearance.
pub const DARK_SHADE: f32 = 0.15;

/// A book's cover in `style`.
#[derive(IntoElement)]
pub struct ShelfCover {
    id: ElementId,
    book: SharedString,
    style: CoverStyle,
    request: Rc<CoverRequest>,
    label: Option<SharedString>,
    /// Drawn smaller than [`COVER_W`] × [`COVER_H`] (the picture is the
    /// same, scaled): 全部项目's row of projects.
    size: Option<(f32, f32)>,
}

impl ShelfCover {
    /// `book`'s cover (its id: the seed and the cache) from `request`
    /// ([`cover_request`]).
    pub fn new(
        id: impl Into<ElementId>,
        book: impl Into<SharedString>,
        style: CoverStyle,
        request: Rc<CoverRequest>,
    ) -> ShelfCover {
        ShelfCover {
            id: id.into(),
            book: book.into(),
            style,
            request,
            label: None,
            size: None,
        }
    }

    /// Shows the cover `w` × `h` instead of [`COVER_W`] × [`COVER_H`].
    pub fn size(mut self, w: f32, h: f32) -> Self {
        self.size = Some((w, h));
        self
    }

    /// Words at the cover's foot (the book's genre), in an ink that reads
    /// on the picture.
    pub fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = Some(label.into());
        self
    }
}

impl RenderOnce for ShelfCover {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = Theme::of(window, cx);
        let p = theme.palette;
        let key = cover_key(&self.book, self.style, &self.request);
        let shown = window.use_keyed_state(self.id.clone(), cx, |_, _| Shown::default());
        let drawn = cx.default_global::<Covers>().get(&key);
        match drawn {
            Some(drawn) => {
                let picture_key = format!("{key}|{}", if p.dark { "dark" } else { "light" });
                let fresh = shown
                    .read(cx)
                    .image
                    .as_ref()
                    .is_none_or(|(k, _)| *k != picture_key);
                if fresh {
                    let image = picture(&drawn, window, cx);
                    let (dark, art) = match *drawn {
                        Drawn::Art { dark, .. } => (dark, true),
                        Drawn::Sand { .. } => (false, false),
                    };
                    let old = shown.update(cx, |s, _| {
                        s.dark = dark;
                        s.art = art;
                        s.image.replace((picture_key, image))
                    });
                    if let Some((_, old)) = old {
                        let _ = window.drop_image(old);
                    }
                }
            }
            None => request(&key, self.style, &self.request, &shown, cx),
        }
        let s = shown.read(cx);
        let image = s.image.as_ref().map(|(_, i)| i.clone());
        let label_ink = match (s.art, s.dark) {
            (true, true) => gpui::hsla(40.0 / 360.0, 0.12, 0.92, 0.66),
            (true, false) => gpui::hsla(30.0 / 360.0, 0.03, 0.44, 1.0),
            _ => p.ink(3).solid(),
        };
        let (w, h) = self.size.unwrap_or((COVER_W, COVER_H));
        div()
            .relative()
            .flex_none()
            .w(px(w))
            .h(px(h))
            .overflow_hidden()
            .rounded(px(2.0))
            .when_some(image, |el, image| {
                el.child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full()
                        .child(img(image).size_full()),
                )
            })
            // In the dark the paper-coloured art covers were the brightest
            // things on the shelf: they lie a little in the shade there
            // (UP, kernel-v5 §15 item 50). The words on them are not dimmed.
            .when(p.dark && s.art, |el| {
                el.child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full()
                        .bg(gpui::black().opacity(DARK_SHADE)),
                )
            })
            .when_some(self.label, |el, label| {
                el.child(
                    div()
                        .absolute()
                        .left(px(14.0))
                        .right(px(10.0))
                        .bottom(px(11.0))
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .font_role(Role::Index)
                        .type_px(theme.scale.micro, theme.scale.line_micro)
                        .text_color(label_ink)
                        .child(label),
                )
            })
    }
}

/// A style's name as the turn button says it.
pub fn style_name(style: CoverStyle, cx: &App) -> SharedString {
    use keys::project_picker::desk::cover_style::names as n;
    t(
        cx,
        match style {
            CoverStyle::Sand => n::SAND,
            CoverStyle::Ridge => n::RIDGE,
            CoverStyle::Quipu => n::QUIPU,
            CoverStyle::Weave => n::WEAVE,
            CoverStyle::Topo => n::TOPO,
            CoverStyle::Cyanotype => n::CYANOTYPE,
            CoverStyle::Rings => n::RINGS,
            CoverStyle::Field => n::FIELD,
            CoverStyle::Cutout => n::CUTOUT,
            CoverStyle::Riso => n::RISO,
            CoverStyle::Stars => n::STARS,
            CoverStyle::Strata => n::STRATA,
            CoverStyle::Bauhaus => n::BAUHAUS,
            CoverStyle::Chars => n::CHARS,
        },
    )
}

type OnTurn = Rc<dyn Fn(CoverStyle, &mut Window, &mut App)>;

/// The round button at the shelf's foot that turns every cover to the next
/// style.
#[derive(IntoElement)]
pub struct CoverTurn {
    style: CoverStyle,
    on_turn: OnTurn,
}

impl CoverTurn {
    /// Showing `style`; `on_turn` gets the next one.
    pub fn new(
        style: CoverStyle,
        on_turn: impl Fn(CoverStyle, &mut Window, &mut App) + 'static,
    ) -> CoverTurn {
        CoverTurn {
            style,
            on_turn: Rc::new(on_turn),
        }
    }
}

impl RenderOnce for CoverTurn {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let name = style_name(self.style, cx);
        let label = tf(
            cx,
            keys::project_picker::desk::cover_style::TURN,
            &[("name", &name)],
        );
        let (style, on_turn) = (self.style, self.on_turn);
        IconButton::new("shelf-cover-turn", Icon::Rotate)
            .label(label)
            .on_click(move |_, window, cx| on_turn(style.next(), window, cx))
    }
}
