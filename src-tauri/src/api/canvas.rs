//! Mind map and Flow chart routes of the automation API, so agents can read
//! and draw a workspace's two free-form canvases (the desktop Mind map and
//! Flow chart views) the same way they manage tasks.
//!
//! Both reuse the desktop's own query/mutate functions. What the views do on
//! top of that is repeated here so an agent's result looks hand-made: thoughts
//! added without a position get the tidy tree layout (shared with the view's
//! Tidy button), and flow chart documents are validated and completed by the
//! model crate before they are stored, because the view refuses (and falls
//! back to its demo for) any payload it cannot parse.

use std::collections::{HashMap, HashSet};

use axum::{extract::{Path, State}, http::HeaderMap, Json};
use serde::{Deserialize, Deserializer};
use serde_json::{json, Value};
use taskitty_model::{
    flowchart_doc::FlowDraft,
    mindmap_tree::{children_of, on_right_side, parent_of, place, root_of, subtree, tidy_layout, LEVEL_GAP, ROW_GAP},
    MindMapThought,
};

use super::{authorize, db_for, ApiError, ApiState, WorkspaceRequest};
use crate::{mutate, query};

/// Where the first topic of an empty map goes: the view seeds its demo
/// thought at the same spot, so the map opens centred on it.
const FIRST_TOPIC_X: f64 = 400.0;
const FIRST_TOPIC_Y: f64 = 300.0;
/// Positions closer than this count as the same spot (the view stores floats).
const POSITION_EPSILON: f64 = 0.5;
/// Vertical space between an existing map and a new topic added below it.
const NEW_TOPIC_GAP: f64 = 3.0 * ROW_GAP;
/// One call may add a whole tree, but not an unbounded one.
const MAX_THOUGHTS_PER_CALL: usize = 500;
const MAX_TITLE_CHARS: usize = 500;
const MAX_BODY_CHARS: usize = 20_000;
/// Mirrors the flow chart document limits: room for any real layout, nothing more.
const MAX_COORDINATE: f64 = 100_000.0;
const MAX_FLOW_TITLE_CHARS: usize = 500;

/// Tells "field missing" (`None`) apart from "field is null" (`Some(None)`),
/// so an update can clear a parent or a body without touching it otherwise.
fn present<'de, T: Deserialize<'de>, D: Deserializer<'de>>(deserializer: D) -> Result<Option<Option<T>>, D::Error> {
    Option::<T>::deserialize(deserializer).map(Some)
}

/// One thought to add, with its sub-thoughts nested under `children`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ThoughtSpec {
    title: String,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    x: Option<f64>,
    #[serde(default)]
    y: Option<f64>,
    #[serde(default)]
    children: Vec<ThoughtSpec>,
}

/// Adds `thoughts` (each with its nested children) as new topics, or under
/// `parent_id` when given.
#[derive(Deserialize)]
pub(super) struct AddThoughts { parent_id: Option<i64>, thoughts: Vec<ThoughtSpec>, workspace: Option<String> }

/// Edits a thought; only the given fields change. `parent_id: null` makes it a
/// top-level topic and `body: null` clears its notes.
#[derive(Deserialize)]
pub(super) struct EditThought {
    title: Option<String>,
    #[serde(default, deserialize_with = "present")]
    body: Option<Option<String>>,
    #[serde(default, deserialize_with = "present")]
    parent_id: Option<Option<i64>>,
    x: Option<f64>,
    y: Option<f64>,
    workspace: Option<String>,
}

/// Removes a thought. Like the view, its children move up a level, unless
/// `recursive` removes the whole branch.
#[derive(Deserialize)]
pub(super) struct RemoveThought { #[serde(default)] recursive: bool, workspace: Option<String> }

/// Re-arranges the whole map, or only the tree of `root_id`, with the tidy layout.
#[derive(Deserialize)]
pub(super) struct TidyMindmap { root_id: Option<i64>, workspace: Option<String> }

/// Replaces the flow chart. `document` is `{nodes, edges, groups}` as an object
/// (or the same as a JSON string); see `taskitty_model::flowchart_doc`.
#[derive(Deserialize)]
pub(super) struct SaveFlowChart { title: String, document: Value, workspace: Option<String> }

fn checked_title(title: &str, at: &str) -> Result<String, ApiError> {
    let title = title.trim();
    if title.is_empty() { return Err(ApiError::bad(format!("{at}title is required"))); }
    if title.chars().count() > MAX_TITLE_CHARS { return Err(ApiError::bad(format!("{at}title is longer than {MAX_TITLE_CHARS} characters"))); }
    Ok(title.to_string())
}

/// Empty notes are stored as NULL, like the view does.
fn checked_body(body: Option<&str>, at: &str) -> Result<Option<String>, ApiError> {
    let body = body.map(str::trim).filter(|b| !b.is_empty());
    if body.is_some_and(|b| b.chars().count() > MAX_BODY_CHARS) { return Err(ApiError::bad(format!("{at}body is longer than {MAX_BODY_CHARS} characters"))); }
    Ok(body.map(str::to_string))
}

fn checked_coordinate(value: f64, field: &str) -> Result<f64, ApiError> {
    if !value.is_finite() || value.abs() > MAX_COORDINATE { return Err(ApiError::bad(format!("{field} must be a number between -{MAX_COORDINATE} and {MAX_COORDINATE}"))); }
    Ok(value)
}

/// Checks a whole tree of specs before anything is written; returns its size.
fn validate_specs(specs: &[ThoughtSpec], path: &str) -> Result<usize, ApiError> {
    let mut count = 0;
    for (index, spec) in specs.iter().enumerate() {
        let at = format!("{path}[{index}].");
        checked_title(&spec.title, &at)?;
        checked_body(spec.body.as_deref(), &at)?;
        match (spec.x, spec.y) {
            (Some(x), Some(y)) => { checked_coordinate(x, &format!("{at}x"))?; checked_coordinate(y, &format!("{at}y"))?; }
            (None, None) => {}
            _ => return Err(ApiError::bad(format!("{at}: give both x and y, or neither for the tidy layout"))),
        }
        count += 1 + validate_specs(&spec.children, &format!("{at}children"))?;
    }
    Ok(count)
}

/// A thought created by this call. `placed` is false when the layout decides
/// its position.
struct Added { id: i64, parent_id: Option<i64>, placed: bool }

fn insert_specs(conn: &crate::sql::Connection, specs: &[ThoughtSpec], parent_id: Option<i64>, added: &mut Vec<Added>, tree: &mut Vec<Value>) -> Result<(), ApiError> {
    for spec in specs {
        let (title, body) = (checked_title(&spec.title, "")?, checked_body(spec.body.as_deref(), "")?);
        let (x, y) = (spec.x.unwrap_or(0.0), spec.y.unwrap_or(0.0));
        let id = mutate::create_mindmap_thought(conn, &title, body.as_deref(), x, y)?;
        if parent_id.is_some() { mutate::save_mindmap_thought(conn, id, &title, body.as_deref(), parent_id, x, y)?; }
        added.push(Added { id, parent_id, placed: spec.x.is_some() });
        let mut children = Vec::new();
        insert_specs(conn, &spec.children, Some(id), added, &mut children)?;
        tree.push(json!({ "id": id, "title": title, "children": children }));
    }
    Ok(())
}

/// Positions for the thoughts in `added` that came without one, laid out like
/// the view's Tidy button would, but without moving anything that is already
/// on the map: a new topic goes below the map (tidy tree around it), new
/// children of an existing thought go on its side of the map, below the
/// branches it already has, and the thoughts below them on that side move
/// down to make room so nothing overlaps. A topic tree that was tidy before
/// is tidied again afterwards (like the Tidy button), so a map an agent builds
/// over several calls stays neat. `items` is the whole map including the
/// additions; the result holds every thought whose position changes.
fn layout_added(items: &[MindMapThought], added: &[Added]) -> HashMap<i64, (f64, f64)> {
    let mut items = items.to_vec();
    let unplaced: HashSet<i64> = added.iter().filter(|a| !a.placed).map(|a| a.id).collect();
    let mut out = HashMap::new();
    let tidy_topics = tidy_topics_before(&items, added);
    let mut touched_topics = Vec::new();
    let is_pending = |id: i64, out: &HashMap<i64, (f64, f64)>| unplaced.contains(&id) && !out.contains_key(&id);

    // Anchors: unplaced thoughts whose parent is not itself waiting for the
    // layout (those are placed with their parent's branch), grouped by parent.
    let mut anchors: Vec<(Option<i64>, Vec<i64>)> = Vec::new();
    for a in added.iter().filter(|a| !a.placed && !a.parent_id.is_some_and(|p| unplaced.contains(&p))) {
        match anchors.iter_mut().find(|(parent, _)| *parent == a.parent_id) {
            Some((_, kids)) => kids.push(a.id),
            None => anchors.push((a.parent_id, vec![a.id])),
        }
    }

    let apply = |items: &mut Vec<MindMapThought>, out: &mut HashMap<i64, (f64, f64)>, positions: HashMap<i64, (f64, f64)>| {
        for (id, pos) in positions.into_iter().filter(|(id, _)| unplaced.contains(id)) {
            if let Some(t) = items.iter_mut().find(|t| t.id == id) { (t.x, t.y) = pos; }
            out.insert(id, pos);
        }
    };

    for (parent, kids) in anchors {
        match parent {
            None => for root in kids {
                // Tidy the new tree around the origin, then move it below the map.
                let branch: HashSet<i64> = subtree(&items, root).into_iter().collect();
                let mut alone: Vec<MindMapThought> = items.iter().filter(|t| branch.contains(&t.id)).cloned().collect();
                alone.iter_mut().filter(|t| t.id == root).for_each(|t| { t.parent_id = None; (t.x, t.y) = (0.0, 0.0); });
                let tidy = tidy_layout(&alone);
                let reach_up = tidy.values().map(|(_, y)| *y).fold(0.0, f64::min);
                let on_map: Vec<&MindMapThought> = items.iter().filter(|t| !branch.contains(&t.id) && !is_pending(t.id, &out)).collect();
                let origin = if on_map.is_empty() {
                    (FIRST_TOPIC_X, FIRST_TOPIC_Y)
                } else {
                    let x = on_map.iter().find(|t| parent_of(&items, t.id).is_none()).map_or(FIRST_TOPIC_X, |t| t.x);
                    (x, on_map.iter().map(|t| t.y).fold(f64::MIN, f64::max) + NEW_TOPIC_GAP - reach_up)
                };
                let shifted = tidy.into_iter().map(|(id, (x, y))| (id, (x + origin.0, y + origin.1))).collect();
                apply(&mut items, &mut out, shifted);
            },
            Some(parent) => {
                let Some(anchor) = items.iter().find(|t| t.id == parent).cloned() else { continue };
                let leaves = |items: &[MindMapThought], id: i64| subtree(items, id).iter().filter(|n| children_of(items, Some(**n)).is_empty()).count().max(1);
                // A topic balances its branches left and right like the tidy
                // layout; deeper thoughts grow away from their topic.
                let is_topic = parent_of(&items, parent).is_none();
                let fixed_side = if on_right_side(&items, parent) { 1.0 } else { -1.0 };
                let existing: Vec<i64> = children_of(&items, Some(parent)).into_iter().filter(|c| !kids.contains(c)).collect();
                let mut weight = [0usize, 0usize]; // right, left
                for child in &existing {
                    let x = items.iter().find(|t| t.id == *child).map_or(anchor.x, |t| t.x);
                    weight[usize::from(x < anchor.x)] += leaves(&items, *child);
                }
                let mut sides: [Vec<i64>; 2] = [Vec::new(), Vec::new()];
                for kid in kids {
                    let side = if is_topic { usize::from(weight[0] > weight[1]) } else { usize::from(fixed_side < 0.0) };
                    weight[side] += leaves(&items, kid);
                    sides[side].push(kid);
                }
                for (side_index, group) in sides.into_iter().enumerate() {
                    if group.is_empty() { continue; }
                    let side = if side_index == 0 { 1.0 } else { -1.0 };
                    // Start below whatever this thought already has on that side.
                    let below = subtree(&items, parent).into_iter()
                        .filter(|id| *id != parent && !is_pending(*id, &out) && !group.contains(id))
                        .filter_map(|id| items.iter().find(|t| t.id == id))
                        .filter(|t| (t.x - anchor.x) * side > 0.0)
                        .map(|t| t.y)
                        .fold(f64::MIN, f64::max);
                    let total: usize = group.iter().map(|kid| leaves(&items, *kid)).sum();
                    let mut cursor = if below == f64::MIN { anchor.y - (total.saturating_sub(1)) as f64 * ROW_GAP / 2.0 } else { below + ROW_GAP };
                    let first_row = cursor;
                    let mut positions = HashMap::new();
                    for kid in group.iter().copied() { place(&items, kid, anchor.x + side * LEVEL_GAP, side, &mut cursor, &mut positions); }
                    apply(&mut items, &mut out, positions);
                    // Make room: other branches of the same topic below the new
                    // rows, on the same side, move down by the rows added.
                    let topic = root_of(&items, parent);
                    let topic_x = items.iter().find(|t| t.id == topic).map_or(anchor.x, |t| t.x);
                    let own: HashSet<i64> = subtree(&items, parent).into_iter().collect();
                    let shift = total as f64 * ROW_GAP;
                    let movable: Vec<i64> = subtree(&items, topic).into_iter()
                        .filter(|id| *id != topic && !own.contains(id) && !is_pending(*id, &out))
                        .filter(|id| items.iter().find(|t| t.id == *id).is_some_and(|t| (t.x - topic_x) * side > 0.0 && t.y >= first_row - POSITION_EPSILON))
                        .collect();
                    for id in movable {
                        if let Some(t) = items.iter_mut().find(|t| t.id == id) { t.y += shift; out.insert(id, (t.x, t.y)); }
                    }
                    if !touched_topics.contains(&topic) { touched_topics.push(topic); }
                }
            }
        }
    }
    // Keep a tidy topic tidy: lay its tree out again, sides and order kept.
    for topic in touched_topics.into_iter().filter(|t| tidy_topics.contains(t)) {
        for (id, pos) in tidy_keeping_sides(&items, topic) {
            let current = items.iter().find(|t| t.id == id).map(|t| (t.x, t.y));
            if out.contains_key(&id) || current.is_some_and(|(x, y)| (x - pos.0).abs() > POSITION_EPSILON || (y - pos.1).abs() > POSITION_EPSILON) {
                out.insert(id, pos);
            }
        }
    }
    out
}

/// The tidy tree layout of one topic, but every branch keeps its side and
/// its order. Unlike the Tidy button (which re-balances branches by leaf
/// count) this is stable: a tidy tree laid out again stays exactly where it
/// is, so it can tell whether a tree is tidy and keep it so after additions.
fn tidy_keeping_sides(items: &[MindMapThought], topic: i64) -> HashMap<i64, (f64, f64)> {
    let mut out = HashMap::new();
    let Some(root) = items.iter().find(|t| t.id == topic) else { return out };
    out.insert(topic, (root.x, root.y));
    let leaves = |id: i64| subtree(items, id).iter().filter(|n| children_of(items, Some(**n)).is_empty()).count().max(1);
    let kids = children_of(items, Some(topic));
    for side in [1.0, -1.0] {
        let branch: Vec<i64> = kids.iter().copied()
            .filter(|k| items.iter().find(|t| t.id == *k).is_some_and(|t| (t.x >= root.x) == (side > 0.0)))
            .collect();
        let total: usize = branch.iter().map(|k| leaves(*k)).sum();
        let mut cursor = root.y - total.saturating_sub(1) as f64 * ROW_GAP / 2.0;
        for kid in branch { place(items, kid, root.x + side * LEVEL_GAP, side, &mut cursor, &mut out); }
    }
    out
}

/// Topics whose tree was tidy (see [`tidy_keeping_sides`]) before this call
/// added anything.
fn tidy_topics_before(items: &[MindMapThought], added: &[Added]) -> HashSet<i64> {
    let new: HashSet<i64> = added.iter().map(|a| a.id).collect();
    let before: Vec<MindMapThought> = items.iter().filter(|t| !new.contains(&t.id)).cloned().collect();
    children_of(&before, None).into_iter()
        .filter(|topic| tidy_keeping_sides(&before, *topic).iter().all(|(id, (x, y))| {
            before.iter().find(|t| t.id == *id).is_some_and(|t| (t.x - x).abs() <= POSITION_EPSILON && (t.y - y).abs() <= POSITION_EPSILON)
        }))
        .collect()
}

/// Lists every thought in creation order: id, title, body, parent_id, x, y
/// (the centre of the node on the canvas).
pub(super) async fn mindmap_list(headers: HeaderMap, State(state): State<ApiState>, Json(req): Json<WorkspaceRequest>) -> Result<Json<Vec<MindMapThought>>, ApiError> {
    authorize(&headers, &state)?; let db = db_for(req.workspace.as_deref())?;
    Ok(Json(db.with_conn(|conn| query::list_mindmap_thoughts(conn))?))
}

/// Adds one or more thoughts, each with nested children, in one transaction.
/// Returns the created ids as the same tree plus every new thought's final row.
pub(super) async fn mindmap_add(headers: HeaderMap, State(state): State<ApiState>, Json(req): Json<AddThoughts>) -> Result<Json<Value>, ApiError> {
    authorize(&headers, &state)?;
    if req.thoughts.is_empty() { return Err(ApiError::bad("thoughts must hold at least one thought")); }
    let total = validate_specs(&req.thoughts, "thoughts")?;
    if total > MAX_THOUGHTS_PER_CALL { return Err(ApiError::bad(format!("at most {MAX_THOUGHTS_PER_CALL} thoughts per call (got {total})"))); }
    let db = db_for(req.workspace.as_deref())?;
    db.with_conn(|conn| {
        if let Some(parent) = req.parent_id {
            if !query::list_mindmap_thoughts(conn)?.iter().any(|t| t.id == parent) { return Err(ApiError::not_found("parent thought not found")); }
        }
        let tx = conn.transaction()?;
        let (mut added, mut tree) = (Vec::new(), Vec::new());
        insert_specs(&tx, &req.thoughts, req.parent_id, &mut added, &mut tree)?;
        let items = query::list_mindmap_thoughts(&tx)?;
        let moved = layout_added(&items, &added);
        for (&id, &(x, y)) in &moved {
            let t = items.iter().find(|t| t.id == id).expect("laid-out thoughts are on the map");
            mutate::save_mindmap_thought(&tx, id, &t.title, t.body.as_deref(), t.parent_id, x, y)?;
        }
        let ids: HashSet<i64> = added.iter().map(|a| a.id).collect();
        let created: Vec<MindMapThought> = query::list_mindmap_thoughts(&tx)?.into_iter().filter(|t| ids.contains(&t.id)).collect();
        tx.commit()?;
        // Existing thoughts that moved to make room (or to keep a tidy tree tidy).
        let made_room = moved.keys().filter(|id| !ids.contains(id)).count();
        Ok(Json(json!({ "count": created.len(), "tree": tree, "thoughts": created, "movedExisting": made_room })))
    })
}

/// Edits a thought's title, body, parent and/or position. Refuses a parent
/// inside the thought's own branch, which would cut it off the map.
pub(super) async fn mindmap_update(headers: HeaderMap, State(state): State<ApiState>, Path(id): Path<i64>, Json(req): Json<EditThought>) -> Result<Json<Value>, ApiError> {
    authorize(&headers, &state)?;
    if req.title.is_none() && req.body.is_none() && req.parent_id.is_none() && req.x.is_none() && req.y.is_none() {
        return Err(ApiError::bad("provide title, body, parent_id, x and/or y"));
    }
    if req.x.is_some() != req.y.is_some() { return Err(ApiError::bad("give both x and y to move a thought")); }
    let db = db_for(req.workspace.as_deref())?;
    db.with_conn(|conn| {
        let items = query::list_mindmap_thoughts(conn)?;
        let mut thought = items.iter().find(|t| t.id == id).cloned().ok_or_else(|| ApiError::not_found("thought not found"))?;
        if let Some(title) = &req.title { thought.title = checked_title(title, "")?; }
        if let Some(body) = &req.body { thought.body = checked_body(body.as_deref(), "")?; }
        if let Some(parent) = req.parent_id {
            if let Some(p) = parent {
                if !items.iter().any(|t| t.id == p) { return Err(ApiError::not_found("parent thought not found")); }
                if subtree(&items, id).contains(&p) { return Err(ApiError::bad("a thought cannot move under itself or its own branch")); }
            }
            thought.parent_id = parent;
        }
        if let (Some(x), Some(y)) = (req.x, req.y) { (thought.x, thought.y) = (checked_coordinate(x, "x")?, checked_coordinate(y, "y")?); }
        mutate::save_mindmap_thought(conn, id, &thought.title, thought.body.as_deref(), thought.parent_id, thought.x, thought.y)?;
        Ok(Json(json!(thought)))
    })
}

/// Removes a thought. Its children move up to its parent (or become topics),
/// as in the view; `recursive` removes the whole branch instead.
pub(super) async fn mindmap_remove(headers: HeaderMap, State(state): State<ApiState>, Path(id): Path<i64>, Json(req): Json<RemoveThought>) -> Result<Json<Value>, ApiError> {
    authorize(&headers, &state)?; let db = db_for(req.workspace.as_deref())?;
    db.with_conn(|conn| {
        let items = query::list_mindmap_thoughts(conn)?;
        if !items.iter().any(|t| t.id == id) { return Err(ApiError::not_found("thought not found")); }
        let tx = conn.transaction()?;
        let (removed, moved_up) = if req.recursive {
            (subtree(&items, id), Vec::new())
        } else {
            let parent = parent_of(&items, id);
            let kids = children_of(&items, Some(id));
            for kid in &kids {
                let k = items.iter().find(|t| t.id == *kid).expect("children come from the same list");
                mutate::save_mindmap_thought(&tx, k.id, &k.title, k.body.as_deref(), parent, k.x, k.y)?;
            }
            (vec![id], kids)
        };
        for thought in &removed { mutate::remove_mindmap_thought(&tx, *thought)?; }
        tx.commit()?;
        Ok(Json(json!({ "removed": removed, "movedUp": moved_up })))
    })
}

/// Tidies the map like the view's Tidy button: every topic keeps its place,
/// its branches are re-arranged left and right. Returns how many moved.
pub(super) async fn mindmap_tidy(headers: HeaderMap, State(state): State<ApiState>, Json(req): Json<TidyMindmap>) -> Result<Json<Value>, ApiError> {
    authorize(&headers, &state)?; let db = db_for(req.workspace.as_deref())?;
    db.with_conn(|conn| {
        let items = query::list_mindmap_thoughts(conn)?;
        let scope: Option<HashSet<i64>> = match req.root_id {
            Some(root) if items.iter().any(|t| t.id == root) => Some(subtree(&items, root).into_iter().collect()),
            Some(_) => return Err(ApiError::not_found("root thought not found")),
            None => None,
        };
        let tx = conn.transaction()?;
        let mut moved = 0;
        for (id, (x, y)) in tidy_layout(&items) {
            if scope.as_ref().is_some_and(|ids| !ids.contains(&id)) { continue; }
            let t = items.iter().find(|t| t.id == id).expect("layout covers listed thoughts");
            if (t.x - x).abs() > POSITION_EPSILON || (t.y - y).abs() > POSITION_EPSILON {
                mutate::save_mindmap_thought(&tx, id, &t.title, t.body.as_deref(), t.parent_id, x, y)?;
                moved += 1;
            }
        }
        tx.commit()?;
        Ok(Json(json!({ "moved": moved })))
    })
}

/// The workspace's flow chart: title and document (`{nodes, edges, groups}`
/// parsed into JSON). `exists` is false while the view still shows its demo.
pub(super) async fn flowchart_get(headers: HeaderMap, State(state): State<ApiState>, Json(req): Json<WorkspaceRequest>) -> Result<Json<Value>, ApiError> {
    authorize(&headers, &state)?; let db = db_for(req.workspace.as_deref())?;
    let Some(chart) = db.with_conn(|conn| query::load_flow_chart(conn))? else {
        return Ok(Json(json!({ "exists": false, "title": "", "document": { "nodes": [], "edges": [], "groups": [] } })));
    };
    // A document the view cannot parse comes back raw, so it can be repaired.
    let document = chart.document.as_deref().map(|raw| serde_json::from_str::<Value>(raw).unwrap_or_else(|_| Value::String(raw.to_string())));
    Ok(Json(json!({ "exists": true, "id": chart.id, "title": chart.title, "document": document.unwrap_or(json!({ "nodes": [], "edges": [], "groups": [] })) })))
}

/// Replaces the flow chart with a validated, completed document. Optional
/// fields get the view's defaults, nodes without x/y are laid out left to
/// right along their edges and groups with `nodeIds` are fitted around them.
pub(super) async fn flowchart_save(headers: HeaderMap, State(state): State<ApiState>, Json(req): Json<SaveFlowChart>) -> Result<Json<Value>, ApiError> {
    authorize(&headers, &state)?;
    let title = req.title.trim();
    if title.is_empty() { return Err(ApiError::bad("title is required")); }
    if title.chars().count() > MAX_FLOW_TITLE_CHARS { return Err(ApiError::bad(format!("title is longer than {MAX_FLOW_TITLE_CHARS} characters"))); }
    let document = match req.document {
        Value::String(raw) => serde_json::from_str(&raw).map_err(|e| ApiError::bad(format!("document is not valid JSON: {e}")))?,
        other => other,
    };
    let draft: FlowDraft = serde_json::from_value(document).map_err(|e| ApiError::bad(format!("document: {e}")))?;
    let finished = draft.finish().map_err(|e| ApiError::bad(format!("document: {e}")))?;
    let raw = serde_json::to_string(&finished.payload).map_err(|e| ApiError::bad(format!("document: {e}")))?;
    let db = db_for(req.workspace.as_deref())?;
    let id = db.with_conn(|conn| mutate::save_flow_chart(conn, title, Some(&raw)))?;
    Ok(Json(json!({
        "id": id, "title": title,
        "nodes": finished.payload.nodes.len(), "edges": finished.payload.edges.len(), "groups": finished.payload.groups.len(),
        "autoPlaced": finished.auto_placed,
    })))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn thought(id: i64, parent_id: Option<i64>, x: f64, y: f64) -> MindMapThought {
        MindMapThought { id, title: format!("t{id}"), body: None, parent_id, x, y }
    }

    #[test]
    fn a_new_topic_on_an_empty_map_starts_where_the_view_does_and_is_tidy() {
        let items = vec![thought(1, None, 0.0, 0.0), thought(2, Some(1), 0.0, 0.0), thought(3, Some(1), 0.0, 0.0)];
        let added = [Added { id: 1, parent_id: None, placed: false }, Added { id: 2, parent_id: Some(1), placed: false }, Added { id: 3, parent_id: Some(1), placed: false }];
        let pos = layout_added(&items, &added);
        assert_eq!(pos[&1], (FIRST_TOPIC_X, FIRST_TOPIC_Y));
        assert_eq!(pos[&2], (FIRST_TOPIC_X + LEVEL_GAP, FIRST_TOPIC_Y), "first branch right");
        assert_eq!(pos[&3], (FIRST_TOPIC_X - LEVEL_GAP, FIRST_TOPIC_Y), "second branch balances left");
    }

    #[test]
    fn a_second_topic_goes_below_the_existing_map() {
        let items = vec![thought(1, None, 400.0, 300.0), thought(2, Some(1), 630.0, 420.0), thought(5, None, 0.0, 0.0)];
        let pos = layout_added(&items, &[Added { id: 5, parent_id: None, placed: false }]);
        assert_eq!(pos[&5], (400.0, 420.0 + NEW_TOPIC_GAP));
    }

    #[test]
    fn new_children_join_their_side_below_existing_branches_and_keep_a_tidy_tree_tidy() {
        // Topic 1 has one branch on the right (2, with leaf 3); 4 and 5 are new.
        let items = vec![
            thought(1, None, 400.0, 300.0), thought(2, Some(1), 630.0, 300.0), thought(3, Some(2), 860.0, 300.0),
            thought(4, Some(1), 0.0, 0.0), thought(5, Some(2), 0.0, 0.0),
        ];
        let added = [Added { id: 4, parent_id: Some(1), placed: false }, Added { id: 5, parent_id: Some(2), placed: false }];
        let pos = layout_added(&items, &added);
        // The tree was tidy, so it is tidied again: branch 2 now centres on two leaves.
        assert_eq!(pos[&4], (400.0 - LEVEL_GAP, 300.0), "the topic balances the new branch to its empty left side");
        assert_eq!(pos[&3], (860.0, 300.0 - ROW_GAP / 2.0));
        assert_eq!(pos[&5], (860.0, 300.0 + ROW_GAP / 2.0), "a deeper thought grows outward, below its sibling");
        assert!(!pos.contains_key(&1) && !pos.contains_key(&2), "unchanged thoughts are not rewritten");
    }

    #[test]
    fn adding_under_a_branch_of_a_tidy_tree_recentres_it_and_pushes_the_next_branch_down() {
        // Topic 1 with left branches 2 (leaf 3) and 4 (leaf 5), laid out tidy; 6 joins branch 2.
        let mut items = vec![thought(1, None, 400.0, 300.0), thought(2, Some(1), 0.0, 0.0), thought(3, Some(2), 0.0, 0.0), thought(4, Some(1), 0.0, 0.0), thought(5, Some(4), 0.0, 0.0)];
        for (id, (x, y)) in tidy_keeping_sides(&items, 1) { let t = items.iter_mut().find(|t| t.id == id).unwrap(); (t.x, t.y) = (x, y); }
        // Put both branches on the left, as a tidy tree with two left branches.
        for t in items.iter_mut().filter(|t| t.id != 1) { t.x = if t.parent_id == Some(1) { 400.0 - LEVEL_GAP } else { 400.0 - 2.0 * LEVEL_GAP }; }
        for (id, (x, y)) in tidy_keeping_sides(&items, 1) { let t = items.iter_mut().find(|t| t.id == id).unwrap(); (t.x, t.y) = (x, y); }
        assert!(tidy_topics_before(&items, &[]).contains(&1), "a laid-out tree counts as tidy");
        items.push(thought(6, Some(2), 0.0, 0.0));
        let pos = layout_added(&items, &[Added { id: 6, parent_id: Some(2), placed: false }]);
        let y = |id: i64| pos.get(&id).map(|p| p.1).unwrap_or_else(|| items.iter().find(|t| t.id == id).unwrap().y);
        assert_eq!(y(6) - y(3), ROW_GAP, "the new leaf sits right below its sibling");
        assert_eq!(y(2), (y(3) + y(6)) / 2.0, "its branch centres on both leaves");
        assert_eq!(y(5) - y(6), ROW_GAP, "the next branch moved down, no overlap");
        assert_eq!(y(1), 300.0, "the topic stays put");
    }

    #[test]
    fn on_a_hand_arranged_map_new_children_make_room_instead_of_overlapping() {
        // Left side of topic 1: branch 2 (leaf 3) above branch 4 (leaf 5), not tidy (x 150).
        let items = vec![
            thought(1, None, 400.0, 300.0),
            thought(2, Some(1), 150.0, 250.0), thought(3, Some(2), -80.0, 250.0),
            thought(4, Some(1), 150.0, 320.0), thought(5, Some(4), -80.0, 320.0),
            thought(6, Some(2), 0.0, 0.0),
        ];
        let pos = layout_added(&items, &[Added { id: 6, parent_id: Some(2), placed: false }]);
        assert_eq!(pos[&6], (150.0 - LEVEL_GAP, 250.0 + ROW_GAP), "below its sibling");
        assert_eq!(pos[&4].1, 320.0 + ROW_GAP, "the branch below moves down one row");
        assert_eq!(pos[&5].1, 320.0 + ROW_GAP);
        assert!(!pos.contains_key(&1) && !pos.contains_key(&3), "everything else stays");
    }

    #[test]
    fn placed_thoughts_keep_their_position_and_anchor_their_unplaced_children() {
        let items = vec![thought(1, None, 100.0, 100.0), thought(2, Some(1), 0.0, 0.0)];
        let added = [Added { id: 1, parent_id: None, placed: true }, Added { id: 2, parent_id: Some(1), placed: false }];
        let pos = layout_added(&items, &added);
        assert!(!pos.contains_key(&1));
        assert_eq!(pos[&2], (100.0 + LEVEL_GAP, 100.0));
    }

    #[test]
    fn specs_are_checked_before_anything_is_written() {
        let specs: Vec<ThoughtSpec> = serde_json::from_str(r#"[{"title":"ok","children":[{"title":"  "}]}]"#).unwrap();
        assert!(validate_specs(&specs, "thoughts").unwrap_err().1.contains("thoughts[0].children[0].title"));
        let specs: Vec<ThoughtSpec> = serde_json::from_str(r#"[{"title":"a","x":1}]"#).unwrap();
        assert!(validate_specs(&specs, "thoughts").is_err());
        assert!(serde_json::from_str::<Vec<ThoughtSpec>>(r#"[{"title":"a","note":"typo"}]"#).is_err(), "unknown fields are refused");
        let specs: Vec<ThoughtSpec> = serde_json::from_str(r#"[{"title":"a","children":[{"title":"b"},{"title":"c"}]}]"#).unwrap();
        assert_eq!(validate_specs(&specs, "thoughts").unwrap(), 3);
    }
}
