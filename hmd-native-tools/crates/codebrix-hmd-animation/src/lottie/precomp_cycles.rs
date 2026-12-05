//! Precompositions that hold themselves, cut in the JSON BEFORE velato reads the document
//! (crate-internal; part of the crate's pass, called by `document_check`).
//!
//! velato draws a precomposition layer by drawing its asset's layers, with no guard: a
//! precomposition that holds itself - directly, or through other precompositions - is entered
//! again without end (work that doubles at every level when two layers hold it, or a stack
//! overflow). THE RULE, the same as the .NET CodeBrix.Imaging.Drawing Lottie renderer's: a
//! precomposition that is already being drawn on the current path is not entered again; the layer
//! that would enter it draws nothing (its own masks and matte are still applied, to nothing).
//!
//! Which layer is cut depends on the PATH (in a cycle A -> B -> A entered at A, B's layer is cut;
//! entered at B, A's layer is), and velato's model has no path. So the pass gives a precomposition
//! one COPY for each set of open precompositions that matters to it - the open ones it can reach -
//! and points each precomposition layer at the copy for its path: the result is a document without
//! cycles that velato draws exactly as the rule says. The original asset serves the paths on which
//! nothing it can reach is open, so a valid document (no cycle) gets no copy and no change at all.
//! Copies are limited ([`MAX_COPIES`]): beyond the limit a layer that would need another copy is
//! cut as well. Every cut is reported.

use std::collections::{HashMap, HashSet};

use serde_json::{json, Map, Value};

use crate::lottie::document_check::layer_label;
use crate::lottie::drawing_lottie_warning::{DrawingLottieWarningKind as K, WarningList};

/// The most precomposition copies the pass makes for one document.
pub(crate) const MAX_COPIES: usize = 256;

/// One precomposition asset (velato keeps the LAST asset of an id).
struct Precomp {
    id: String,
    /// Its place in the "assets" array.
    position: usize,
    /// Its layers as the pass found them.
    layers: Vec<Value>,
    /// (layer index, precomposition held) for each visible precomposition layer that names one.
    holds: Vec<(usize, usize)>,
}

/// Cuts every precomposition cycle of the document (see the module comment).
pub(crate) fn cut(map: &mut Map<String, Value>, warnings: &mut WarningList) {
    let Some(assets) = map.get_mut("assets").and_then(Value::as_array_mut) else { return };
    let mut taken: HashSet<String> = HashSet::new();
    let mut index: HashMap<String, usize> = HashMap::new();
    let mut precomps: Vec<Precomp> = Vec::new();
    for (position, asset) in assets.iter().enumerate() {
        let Some(id) = asset.get("id").and_then(Value::as_str) else { continue };
        taken.insert(id.to_string());
        let Some(layers) = asset.get("layers").and_then(Value::as_array) else { continue };
        let precomp = Precomp { id: id.to_string(), position, layers: layers.clone(), holds: Vec::new() };
        match index.get(id) {
            Some(&i) => precomps[i] = precomp,
            None => {
                index.insert(id.to_string(), precomps.len());
                precomps.push(precomp);
            }
        }
    }
    for precomp in &mut precomps {
        for (j, layer) in precomp.layers.iter().enumerate() {
            let visible = layer.get("hd").and_then(Value::as_bool) != Some(true);
            if visible && layer.get("ty").and_then(Value::as_u64) == Some(0) {
                if let Some(&held) = layer.get("refId").and_then(Value::as_str).and_then(|r| index.get(r)) {
                    precomp.holds.push((j, held));
                }
            }
        }
    }
    if !has_cycle(&precomps) {
        return;
    }

    // reach[p][q]: precomposition p holds q, directly or through others.
    let n = precomps.len();
    let mut reach = vec![vec![false; n]; n];
    for (p, row) in reach.iter_mut().enumerate() {
        let mut stack: Vec<usize> = precomps[p].holds.iter().map(|&(_, q)| q).collect();
        while let Some(q) = stack.pop() {
            if !row[q] {
                row[q] = true;
                stack.extend(precomps[q].holds.iter().map(|&(_, r)| r));
            }
        }
    }

    let mut fresh = |base: &str| -> String {
        let mut k = 1;
        loop {
            let id = format!("{base}#cycle{k}");
            if taken.insert(id.clone()) {
                return id;
            }
            k += 1;
        }
    };
    let nowhere = fresh("");
    // (precomposition, the open precompositions it can reach, sorted) -> the asset id drawn for it
    let mut copies: HashMap<(usize, Vec<usize>), String> = HashMap::new();
    let mut work: Vec<(usize, Vec<usize>, String)> = (0..n).map(|p| (p, Vec::new(), precomps[p].id.clone())).collect();
    let mut added: Vec<Value> = Vec::new();
    while let Some((p, open, id)) = work.pop() {
        let mut inside = open.clone();
        inside.push(p);
        inside.sort_unstable();
        let mut layers = precomps[p].layers.clone();
        for &(j, held) in &precomps[p].holds {
            let label = || layers_label(&precomps[p], j);
            let target = if inside.binary_search(&held).is_ok() {
                warnings.add(K::PrecompositionCycleCut, format!("{} holds precomposition '{}', which it is already inside: not entered again there (each precomposition is drawn once on a path into it).", label(), precomps[held].id));
                nowhere.clone()
            } else {
                let key: Vec<usize> = inside.iter().copied().filter(|&o| reach[held][o]).collect();
                if key.is_empty() {
                    precomps[held].id.clone()
                } else if let Some(copy) = copies.get(&(held, key.clone())) {
                    copy.clone()
                } else if copies.len() >= MAX_COPIES {
                    warnings.add(K::PrecompositionCycleCut, format!("{} holds precomposition '{}' on a path through precompositions that hold themselves, which would need more than {MAX_COPIES} copies of precompositions to draw: not drawn there.", label(), precomps[held].id));
                    nowhere.clone()
                } else {
                    let copy = fresh(&precomps[held].id);
                    copies.insert((held, key.clone()), copy.clone());
                    work.push((held, key, copy.clone()));
                    copy
                }
            };
            if let Some(layer) = layers[j].as_object_mut() {
                layer.insert("refId".to_string(), json!(target));
            }
        }
        if open.is_empty() {
            if let Some(asset) = assets[precomps[p].position].as_object_mut() {
                asset.insert("layers".to_string(), Value::Array(layers));
            }
        } else {
            let mut asset: Map<String, Value> = assets[precomps[p].position].as_object().map(|a| a.iter().filter(|(k, _)| k.as_str() != "layers").map(|(k, v)| (k.clone(), v.clone())).collect()).unwrap_or_default();
            asset.insert("id".to_string(), json!(id));
            asset.insert("layers".to_string(), Value::Array(layers));
            added.push(Value::Object(asset));
        }
    }
    assets.extend(added);
}

fn layers_label(precomp: &Precomp, layer: usize) -> String {
    match precomp.layers[layer].as_object() {
        Some(obj) => layer_label(obj, Some(&precomp.id)),
        None => format!("a layer of precomposition '{}'", precomp.id),
    }
}

/// True when a precomposition holds itself (an iterative depth-first search).
fn has_cycle(precomps: &[Precomp]) -> bool {
    // 0 not visited, 1 on the current path, 2 done
    let mut state = vec![0u8; precomps.len()];
    for start in 0..precomps.len() {
        if state[start] != 0 {
            continue;
        }
        let mut stack: Vec<(usize, usize)> = vec![(start, 0)];
        state[start] = 1;
        while let Some(top) = stack.last_mut() {
            let (p, next) = *top;
            if let Some(&(_, q)) = precomps[p].holds.get(next) {
                top.1 += 1;
                match state[q] {
                    1 => return true,
                    0 => {
                        state[q] = 1;
                        stack.push((q, 0));
                    }
                    _ => {}
                }
            } else {
                state[p] = 2;
                stack.pop();
            }
        }
    }
    false
}
