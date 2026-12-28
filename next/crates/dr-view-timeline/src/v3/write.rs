use super::{interaction::Receipt, *};
use dr_model::pos::PosKey;
use dr_workspace::{
    Actor, RecordKey, RecordObservation, WritePreconditions, WsError,
    commands::{
        BookIn, EntityIn,
        v3::{
            timeline,
            types::{TimelinePin, TimelineView},
        },
    },
};
use futures::StreamExt;
use serde_json::{Map, Value};

pub(super) type Job = Box<dyn FnOnce() + Send>;
pub(super) enum ViewEdit {
    Rename(String),
    SetLayerName {
        layer: u32,
        name: Option<String>,
    },
    SetLaneHidden(String, bool),
    RestoreHiddenLanes,
    /// A lane one place up (-1) or down (1): the lanes are the left
    /// column's order of the bound level, so this moves where the entry
    /// lives in that level (`entry.move`).
    Reorder(String, isize),
}

/// The guard is that of the displayed F6 snapshot the edit was made from.
/// Never replace it with a fresh one when submitting a draft.
#[derive(Clone)]
pub(super) struct ViewScope {
    pub book: String,
    pub view: String,
    pub guard: WritePreconditions,
    /// The view's lanes, in order.
    pub lanes: Vec<String>,
}

/// The view as a row was drawn from it. An edit made from the row is held to
/// that snapshot; its guard copies every record the snapshot shows, so it is
/// made for the edit and not for every row of every frame.
#[derive(Clone)]
pub(super) struct ShownView {
    book: Rc<Book>,
    view: String,
}

impl ShownView {
    pub fn scope(&self) -> Option<ViewScope> {
        let book = self.book.v3()?;
        let view = book
            .timeline_views
            .iter()
            .find(|v| v.id == self.view && v.deleted_at.is_none())?;
        Some(ViewScope {
            book: self.book.id.clone(),
            view: self.view.clone(),
            guard: book.guard(),
            lanes: view.lanes.clone(),
        })
    }
}

fn run_view_edit(lib: &Library, scope: ViewScope, edit: ViewEdit) -> Result<(), WsError> {
    let (command, input) = match edit {
        ViewEdit::Rename(name) => (
            "timeline_view.rename",
            serde_json::json!({"book":scope.book,"view":scope.view,"name":name}),
        ),
        ViewEdit::SetLayerName { layer, name } => (
            "timeline_view.set_layer_name",
            serde_json::json!({"book":scope.book,"view":scope.view,"layer":layer,"name":name}),
        ),
        ViewEdit::SetLaneHidden(lane, hidden) => (
            "timeline_view.set_lane_hidden",
            serde_json::json!({"book":scope.book,"view":scope.view,"lane":lane,"hidden":hidden}),
        ),
        ViewEdit::RestoreHiddenLanes => (
            "timeline_view.restore_hidden_lanes",
            serde_json::json!({"book":scope.book,"view":scope.view}),
        ),
        ViewEdit::Reorder(lane, delta) => {
            // Moving a lane up or down is moving where it lives in the
            // bound level (2026-12-04): it goes beside the lane it passes.
            let i = scope
                .lanes
                .iter()
                .position(|id| id == &lane)
                .ok_or_else(|| WsError::NotFound {
                    what: "timeline lane",
                    id: lane.clone(),
                })?;
            let j = i.saturating_add_signed(delta).min(scope.lanes.len() - 1);
            if i == j {
                return Ok(());
            }
            let input = dr_shell::v3::tabs::move_beside_input(
                lib,
                &scope.book,
                &lane,
                &scope.lanes[j],
                j > i,
            )?;
            ("entry.move", input)
        }
    };
    lib.call_guarded(&Actor::User, command, input, scope.guard)?;
    Ok(())
}

pub fn fresh_id(_: &str) -> String {
    dr_model::id::new_uuid_v7()
}

fn record(value: impl serde::Serialize, key: &str) -> Result<Value, WsError> {
    let mut value = serde_json::to_value(value).map_err(|e| WsError::Internal(e.to_string()))?;
    value.as_object_mut().unwrap().remove(key);
    Ok(value)
}

// Compare the entire preimage that a replacement writes, including fields
// projected to null (not just records omitted from the effective query).
// Absent nullable fields/empty collections carry no data to overwrite.
fn covers(raw: &Value, expected: &Value) -> bool {
    if let Value::Object(expected) = expected {
        let Some(raw) = raw.as_object() else {
            return false;
        };
        raw.keys().all(|k| expected.contains_key(k))
            && expected.iter().all(|(k, v)| match raw.get(k) {
                Some(raw) => covers(raw, v),
                None => v.is_null() || v.as_object().is_some_and(Map::is_empty),
            })
    } else {
        raw == expected
    }
}

pub(super) fn complete_pin(raw: Option<&Value>, pin: &TimelinePin) -> Result<(), WsError> {
    let mut raw = raw.cloned();
    // A binding to an entry in Recently Deleted reads as none; the write
    // keeps it.
    if pin.entry.is_none()
        && let Some(raw) = raw.as_mut().and_then(Value::as_object_mut)
    {
        raw.remove("entry");
    }
    require_coverage(raw.as_ref(), &record(pin, "id")?)
}

fn require_coverage(raw: Option<&Value>, expected: &Value) -> Result<(), WsError> {
    if raw.is_some_and(|raw| covers(raw, expected)) {
        Ok(())
    } else {
        Err(WsError::Conflict(
            "timeline projection is incomplete".into(),
        ))
    }
}

/// The stored state of one scale pin (`null`: not stored), observed before
/// anything is read to build its replacement.
pub(super) fn observe_pin(
    lib: &Library,
    book: &str,
    view: &str,
    pin: &str,
) -> Result<RecordObservation, WsError> {
    observe(lib, book, RecordKey::timeline_view(view).at(["pins", pin]))
}

pub(super) fn observe(
    lib: &Library,
    book: &str,
    key: RecordKey,
) -> Result<RecordObservation, WsError> {
    Ok(lib
        .observe_records(&format!("book:{book}"), &[key])?
        .remove(0))
}

/// A replacement held to the record it was built from.
pub(super) fn replace(
    lib: &Library,
    command: &str,
    input: Value,
    stored: RecordObservation,
) -> Result<(), WsError> {
    lib.call_guarded(
        &Actor::User,
        command,
        input,
        WritePreconditions::from_records([stored]),
    )?;
    Ok(())
}

impl Timeline {
    fn ensure_writer(
        &mut self,
        cx: &mut Context<Self>,
    ) -> &futures::channel::mpsc::UnboundedSender<write::Job> {
        // Closing the panel drops the sender. Drain accepted author writes
        // before releasing the jobs' library handles.
        self.writer.get_or_insert_with(|| {
            let (tx, mut rx) = futures::channel::mpsc::unbounded::<Job>();
            cx.background_executor()
                .spawn(async move {
                    while let Some(job) = rx.next().await {
                        job();
                    }
                })
                .detach();
            tx
        })
    }
    pub(super) fn write(
        &mut self,
        cx: &mut Context<Self>,
        f: impl FnOnce(Library, String) -> Result<(), WsError> + Send + 'static,
    ) {
        self.write_tag(cx, None, f);
    }
    pub(super) fn write_tag(
        &mut self,
        cx: &mut Context<Self>,
        receipt: Option<Receipt>,
        f: impl FnOnce(Library, String) -> Result<(), WsError> + Send + 'static,
    ) {
        let draft = self.submitting.take();
        let Some(lib) = self.lib.clone() else {
            self.editing = draft.or(self.editing.take());
            return;
        };
        let book = self.book.id.clone();
        let submitted_book = book.clone();
        let (tx, rx) = futures::channel::oneshot::channel();
        let job = Box::new(move || {
            let _ = tx.send(f(lib, book));
        });
        if self.ensure_writer(cx).unbounded_send(job).is_err() {
            self.editing = draft.or(self.editing.take());
            return;
        }
        cx.spawn(async move |this, cx| {
            let result = rx
                .await
                .unwrap_or_else(|_| Err(WsError::Internal("timeline write queue closed".into())));
            this.update(cx, |timeline, cx| {
                if let Some(mut draft) = draft
                    && timeline.latest_edit == Some(draft.field.entity_id())
                {
                    if result.is_err()
                        && timeline.book.id == submitted_book
                        && timeline.editing.is_none()
                    {
                        draft.failed = true;
                        timeline.editing = Some(draft);
                    } else {
                        timeline.latest_edit = None;
                    }
                }
                timeline.settle(receipt.as_ref(), result.is_err());
                if let Err(error) = result {
                    log::warn!("v3 timeline write failed: {error}");
                    let text = t(cx, keys::common::SAVE_FAILED);
                    timeline
                        .ws
                        .update(cx, |ws, cx| ws.toast_error(text, cx))
                        .ok();
                }
                timeline.reconcile_pending();
                cx.notify();
            })
            .ok();
        })
        .detach();
    }
    /// What was drawn ahead of a write is in the book, or `failed` and is
    /// drawn no more. A later change of the same thing is left alone.
    fn settle(&mut self, receipt: Option<&Receipt>, failed: bool) {
        match receipt {
            Some(Receipt::Place(turn, entry)) => {
                if let Some(p) = self.pending.get_mut(entry)
                    && p.turn == *turn
                {
                    p.settled = true;
                    if failed {
                        self.pending.remove(entry);
                    }
                }
            }
            Some(Receipt::Pin(view, pin)) => {
                if let Some(p) = self.pending_pins.get_mut(&pin.id)
                    && p.view == *view
                    && p.pin == *pin
                {
                    p.settled = true;
                    if failed {
                        self.pending_pins.remove(&pin.id);
                    }
                }
            }
            None => {}
        }
    }
    pub fn create_view(&mut self, id: String, name: String, cx: &mut Context<Self>) {
        let level = self.view().and_then(|v| v.level.clone());
        self.selected = Some(id.clone());
        self.remember(cx);
        self.write(cx, move |lib, book| {
            // Held to this view not being stored: one made under the same
            // id meanwhile is not replaced.
            let stored = observe(&lib, &book, RecordKey::timeline_view(&id))?;
            if !stored.value.is_null() {
                return Err(WsError::Conflict("timeline view already exists".into()));
            }
            let views = lib
                .run::<timeline::ViewList>(&Actor::User, BookIn { book: book.clone() })?
                .output;
            let pos = views
                .iter()
                .filter(|v| v.deleted_at.is_none())
                .filter_map(|v| v.pos.as_deref())
                .filter_map(|p| PosKey::parse(p).ok())
                .max()
                .map(|p| p.after())
                .unwrap_or_else(PosKey::first);
            replace(
                &lib,
                "timeline_view.put",
                serde_json::to_value(timeline::PutIn {
                    book,
                    view: TimelineView {
                        id,
                        name,
                        pos: Some(pos.to_string()),
                        // A new view binds the level the one shown binds
                        // (2026-12-04 作者定：视图绑一个层级).
                        level,
                        lanes: vec![],
                        hidden_lanes: vec![],
                        placements: vec![],
                        pins: vec![],
                        layer_names: std::collections::BTreeMap::new(),
                        deleted_at: None,
                    },
                })
                .map_err(|e| WsError::Internal(e.to_string()))?,
                stored,
            )?;
            Ok(())
        });
    }
    pub fn delete_view(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.view().map(|v| v.id.clone()) else {
            return;
        };
        self.popup = None;
        self.write(cx, move |lib, book| {
            lib.run::<timeline::ViewDelete>(&Actor::User, EntityIn { book, id })?;
            Ok(())
        });
    }
    pub fn reorder_lane(&mut self, lane: String, delta: isize, cx: &mut Context<Self>) {
        if let Some(id) = self.view().map(|v| v.id.clone()) {
            self.edit_view(id, ViewEdit::Reorder(lane, delta), cx);
        }
    }
    pub fn set_lane_hidden(&mut self, lane: String, hidden: bool, cx: &mut Context<Self>) {
        if let Some(id) = self.view().map(|v| v.id.clone()) {
            self.edit_view(id, ViewEdit::SetLaneHidden(lane, hidden), cx);
        }
    }
    pub fn restore_hidden_lanes(&mut self, cx: &mut Context<Self>) {
        let Some(view) = self.view() else {
            return;
        };
        if view.hidden_lanes.is_empty() {
            return;
        }
        let id = view.id.clone();
        self.edit_view(id, ViewEdit::RestoreHiddenLanes, cx);
        cx.notify();
    }
    /// Create a brand-new timeline view bound to `level` via the atomic
    /// `timeline_view.create_from_level` command and switch selection to it
    /// without mutating the previously selected view.
    pub fn create_view_from_level(&mut self, level: String, cx: &mut Context<Self>) {
        self.popup = None;
        let Some(lib) = self.lib.clone() else {
            cx.notify();
            return;
        };
        let book = self.book.id.clone();
        let submitted_book = book.clone();
        let (tx, rx) = futures::channel::oneshot::channel();
        let job = Box::new(move || {
            let result = lib
                .run::<timeline::ViewCreateFromLevel>(
                    &Actor::User,
                    timeline::CreateFromLevelIn {
                        book,
                        level,
                        name: None,
                    },
                )
                .map(|receipt| receipt.output.id);
            let _ = tx.send(result);
        });
        if self.ensure_writer(cx).unbounded_send(job).is_err() {
            cx.notify();
            return;
        }
        cx.spawn(async move |this, cx| {
            let result = rx
                .await
                .unwrap_or_else(|_| Err(WsError::Internal("timeline write queue closed".into())));
            this.update(cx, |timeline, cx| {
                match result {
                    Ok(id) => {
                        if timeline.book.id == submitted_book {
                            timeline.selected = Some(id);
                            timeline.remember(cx);
                        }
                    }
                    Err(error) => {
                        log::warn!("v3 timeline create_from_level failed: {error}");
                        let text = t(cx, keys::common::SAVE_FAILED);
                        timeline
                            .ws
                            .update(cx, |ws, cx| ws.toast_error(text, cx))
                            .ok();
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }
    /// The one plus of the lane-name column: a new entry in the level the
    /// view binds, with that level's default template and 「未命名条目」, as
    /// the left column's 「＋」 on a level row and the 「新建」 page make one
    /// (2026-12-04 作者定：视图绑一个层级). It appears in the left column,
    /// and is a lane here.
    pub fn create_lane_entry(&mut self, cx: &mut Context<Self>) {
        let Some(level) = self.view().and_then(|v| v.level.clone()) else {
            return;
        };
        let template = self
            .book
            .v3()
            .and_then(|v| v.levels.get(level.as_str()).cloned())
            .and_then(|lvl| lvl.settings.default_template.clone())
            .filter(|tid| self.book.v3().is_some_and(|v| v.template(tid).is_some()));
        let title = t(cx, keys::k4_book::UNTITLED_ENTRY).to_string();
        self.popup = None;
        self.write(cx, move |lib, book| {
            let mut input = serde_json::json!({
                "book": book,
                "parent": level,
                "title": title,
            });
            if let Some(tid) = template {
                input["template"] = serde_json::json!(tid);
            }
            lib.call(&Actor::User, "entry.create", input)?;
            Ok(())
        });
    }
    pub fn create_entry_in_lane(&mut self, lane: String, cx: &mut Context<Self>) {
        self.create_entry_in_lane_at(lane, None, cx);
    }
    pub fn create_entry_in_lane_at(
        &mut self,
        lane: String,
        at_override: Option<f64>,
        cx: &mut Context<Self>,
    ) {
        let Some(view_id) = self.view().map(|v| v.id.clone()) else {
            return;
        };
        let untitled = t(cx, keys::common::UNTITLED).to_string();
        self.popup = None;
        self.write(cx, move |lib, book| {
            let lane_entry = lib.call(
                &Actor::User,
                "entry.get",
                serde_json::json!({"book": book, "id": lane}),
            )?["output"]
                .clone();
            if !lane_entry["deleted_at"].is_null() {
                return Err(WsError::NotFound {
                    what: "entry",
                    id: lane,
                });
            }
            // A lane holds what is hung on it (DV, 2026-11-16): a new entry
            // on it is hung on it, and the kernel turns its 「收别处的条目」
            // on in the same step when nothing was hung on it yet
            // (2026-12-04).
            let create_input = serde_json::json!({
                "book": book,
                "title": untitled,
                "host": &lane,
            });
            let created = lib.call(&Actor::User, "entry.create", create_input)?;
            let entry_id = created["output"]["id"]
                .as_str()
                .ok_or_else(|| WsError::Internal("entry.create returned no id".into()))?
                .to_owned();
            if let Some(at) = at_override.filter(|a| a.is_finite()) {
                lib.call(
                    &Actor::User,
                    "timeline_view.place",
                    serde_json::json!({
                        "book": book,
                        "view": view_id,
                        "entry": entry_id,
                        "lane": lane,
                        "at": at,
                        "span": serde_json::Value::Null,
                    }),
                )?;
            }
            Ok(())
        });
    }
    pub(super) fn shown_view(&self) -> Option<ShownView> {
        Some(ShownView {
            book: self.book.clone(),
            view: self.view()?.id.clone(),
        })
    }
    fn scope_for(&self, id: &str) -> Option<ViewScope> {
        ShownView {
            book: self.book.clone(),
            view: id.into(),
        }
        .scope()
    }
    pub(super) fn edit_view(&mut self, id: String, edit: ViewEdit, cx: &mut Context<Self>) {
        let Some(mut scope) = self.scope_for(&id) else {
            return;
        };
        if let Some(draft) = &self.submitting {
            scope.guard = draft.guard.clone();
        }
        self.edit_view_at(scope, edit, cx);
    }
    pub(super) fn edit_view_at(
        &mut self,
        scope: ViewScope,
        edit: ViewEdit,
        cx: &mut Context<Self>,
    ) {
        if scope.book != self.book.id {
            return;
        }
        self.popup = None;
        self.write(cx, move |lib, _| run_view_edit(&lib, scope, edit));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn fixture() -> (tempfile::TempDir, Library, String, TimelineView) {
        let dir = tempfile::tempdir().unwrap();
        let store = dr_store::Library::open(dir.path(), dr_workspace::library_options("0.2.0-dev"))
            .unwrap();
        let made = dr_testkit::seed::generate_v3(
            dr_testkit::seed::Preset::Tiny,
            dr_testkit::seed::DEFAULT_SEED,
        )
        .unwrap();
        let id = made.books[0].book_id().to_string();
        made.write_to(&store).unwrap();
        store.close().unwrap();
        let lib = Library::open_dir(dir.path(), "0.2.0-dev").unwrap();
        let mut view = listed(&lib, &id);
        lib.run::<timeline::PinPut>(
            &Actor::User,
            timeline::PinIn {
                book: id.clone(),
                view: view.id.clone(),
                pin: TimelinePin {
                    id: "coverage-pin".into(),
                    at: 3.,
                    span: Some(2.5),
                    label: "Synthetic coverage pin".into(),
                    color: Some("#123456".into()),
                    row: None,
                    entry: None,
                },
            },
        )
        .unwrap();
        view = listed(&lib, &id);
        (dir, lib, id, view)
    }
    fn listed(lib: &Library, id: &str) -> TimelineView {
        lib.run::<timeline::ViewList>(&Actor::User, BookIn { book: id.into() })
            .unwrap()
            .output
            .remove(0)
    }

    #[::core::prelude::v1::test]
    fn pin_coverage_checks_each_replaced_field() {
        let (_dir, lib, book, view) = fixture();
        let raw =
            lib.observe(&format!("book:{book}")).unwrap().value["timeline_views"][&view.id]["pins"]
                ["coverage-pin"]
                .clone();
        let pin = view.pins.iter().find(|p| p.id == "coverage-pin").unwrap();
        complete_pin(Some(&raw), pin).unwrap();
        for (field, value) in [
            ("at", json!(99.)),
            ("span", json!(9.)),
            ("label", json!("Synthetic hidden label")),
            ("color", json!("#654321")),
            ("row", json!(2)),
            ("future_field", json!({"synthetic":"retained"})),
        ] {
            let mut changed = raw.clone();
            changed[field] = value;
            assert!(
                matches!(complete_pin(Some(&changed), pin), Err(WsError::Conflict(_))),
                "{field}"
            );
        }
        lib.shutdown().unwrap();
    }

    #[::core::prelude::v1::test]
    fn local_edits_use_the_displayed_frontier_and_retry_preserves_other_writers() {
        let (_dir, lib, book, view) = fixture();
        // The guard of a displayed snapshot: the digest of the view it shows.
        let displayed = || {
            WritePreconditions::default().with_shown(
                lib.observe_records(
                    &format!("book:{book}"),
                    &[RecordKey::timeline_view(&view.id)],
                )
                .unwrap()
                .into_iter()
                .map(Into::into),
            )
        };
        let mut scope = ViewScope {
            book: book.clone(),
            view: view.id.clone(),
            guard: displayed(),
            lanes: view.lanes.clone(),
        };
        let mut pin = view
            .pins
            .iter()
            .find(|p| p.id == "coverage-pin")
            .unwrap()
            .clone();
        pin.color = Some("#654321".into());
        lib.run::<timeline::PinPut>(
            &Actor::User,
            timeline::PinIn {
                book: book.clone(),
                view: view.id.clone(),
                pin,
            },
        )
        .unwrap();
        let after_other = lib.observe(&format!("book:{book}")).unwrap();
        assert!(matches!(
            run_view_edit(
                &lib,
                scope.clone(),
                ViewEdit::Rename("Synthetic stale edit".into())
            ),
            Err(WsError::Conflict(_))
        ));
        assert_eq!(
            lib.observe(&format!("book:{book}")).unwrap().version,
            after_other.version
        );
        scope.guard = displayed();
        run_view_edit(
            &lib,
            scope,
            ViewEdit::Rename("Synthetic explicit retry".into()),
        )
        .unwrap();
        let raw =
            lib.observe(&format!("book:{book}")).unwrap().value["timeline_views"][&view.id].clone();
        assert_eq!(raw["name"], "Synthetic explicit retry");
        assert_eq!(raw["pins"]["coverage-pin"]["color"], "#654321");
        lib.shutdown().unwrap();
    }
}
