//! Bound layout work before emitting any evidence for a capture.

use crate::{
    headings,
    snapshot::{AxInfo, Snapshot},
};
use rgaa_analysis::{analysis_error, PageCapture, Result};
use serde::de::{self, IgnoredAny, SeqAccess, Visitor};
use serde::{Deserialize, Deserializer};
use std::{fmt, marker::PhantomData};

const MAX_CAPTURE_BYTES: usize = 64 * 1024 * 1024;
const MAX_RECORDS: usize = 50_000;
// P-07 requires support for 3,000 nodes. Allow both geometry passes their
// full worst-case comparison count at that size, sharing one page budget.
const MAX_GEOMETRY_CHECKS: usize = 2 * 3_000 * 3_000;
// A reference may reprocess or copy data much larger than the reference itself.
const MAX_REFERENCED_BYTES: usize = 64 * 1024 * 1024;

fn charge(remaining: &mut usize, amount: usize, kind: &str) -> Result<()> {
    *remaining = remaining
        .checked_sub(amount)
        .ok_or_else(|| analysis_error("layout", format!("budget de capture dépassé : {kind}")))?;
    Ok(())
}

// Count nested records without allocating a Vec of deserialized elements.
// Oversized collections fail before Snapshot can allocate storage for them.
trait NestedRecords {
    fn records(&self) -> usize;
}

impl NestedRecords for IgnoredAny {
    fn records(&self) -> usize {
        0
    }
}

struct Count<T>(usize, PhantomData<T>);

impl<T> Default for Count<T> {
    fn default() -> Self {
        Self(0, PhantomData)
    }
}

impl<T> NestedRecords for Count<T> {
    fn records(&self) -> usize {
        self.0
    }
}

impl<'de, T: Deserialize<'de> + NestedRecords> Deserialize<'de> for Count<T> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        struct Counter<T>(PhantomData<T>);

        impl<'de, T: Deserialize<'de> + NestedRecords> Visitor<'de> for Counter<T> {
            type Value = Count<T>;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("une liste d'enregistrements")
            }

            fn visit_seq<A: SeqAccess<'de>>(
                self,
                mut seq: A,
            ) -> std::result::Result<Count<T>, A::Error> {
                let mut total = 0;
                while let Some(item) = seq.next_element::<T>()? {
                    total += 1 + item.records();
                    if total > MAX_RECORDS {
                        return Err(de::Error::custom(
                            "budget de capture dépassé : enregistrements",
                        ));
                    }
                }
                Ok(Count(total, PhantomData))
            }
        }

        deserializer.deserialize_seq(Counter(PhantomData))
    }
}

#[derive(Deserialize)]
struct NodeShape {
    #[serde(default)]
    handlers: Count<IgnoredAny>,
}

impl NestedRecords for NodeShape {
    fn records(&self) -> usize {
        self.handlers.0
    }
}

#[derive(Deserialize)]
struct AxShape {
    #[serde(default)]
    states: Count<IgnoredAny>,
}

impl NestedRecords for AxShape {
    fn records(&self) -> usize {
        self.states.0
    }
}

#[derive(Deserialize)]
struct TableShape {
    #[serde(default)]
    rows: Count<Count<IgnoredAny>>,
}

impl NestedRecords for TableShape {
    fn records(&self) -> usize {
        self.rows.0
    }
}

#[derive(Deserialize)]
struct ActionShape {
    #[serde(default)]
    produced: Count<IgnoredAny>,
    #[serde(default, alias = "axBefore")]
    ax_before: Option<AxShape>,
    #[serde(default, alias = "axAfter")]
    ax_after: Option<AxShape>,
}

impl NestedRecords for ActionShape {
    fn records(&self) -> usize {
        self.produced.0
            + self.ax_before.as_ref().map_or(0, NestedRecords::records)
            + self.ax_after.as_ref().map_or(0, NestedRecords::records)
    }
}

#[derive(Deserialize)]
struct SnapshotShape {
    #[serde(default)]
    nodes: Count<NodeShape>,
    #[serde(default)]
    ax: Count<AxShape>,
    #[serde(default)]
    tables: Count<TableShape>,
    #[serde(default)]
    actions: Count<ActionShape>,
}

pub(crate) fn check_input(page: &PageCapture<'_>) -> Result<()> {
    let mut bytes = MAX_CAPTURE_BYTES;
    charge(&mut bytes, page.dom_snapshot.json.len(), "octets")?;
    let mut records = MAX_RECORDS;
    if let Some(tree) = page.ax_tree {
        charge(&mut records, tree.nodes.len(), "enregistrements")?;
        for node in &tree.nodes {
            charge(
                &mut bytes,
                node.role.len().saturating_add(node.name.len()),
                "octets",
            )?;
        }
    }
    let shape: SnapshotShape = serde_json::from_str(&page.dom_snapshot.json)
        .map_err(|error| analysis_error("layout", format!("DOM snapshot illisible : {error}")))?;
    for len in [shape.nodes.0, shape.ax.0, shape.tables.0, shape.actions.0] {
        charge(&mut records, len, "enregistrements")?;
    }
    Ok(())
}

fn ax_size(ax: &AxInfo) -> usize {
    ax.role.len()
        + ax.live.as_deref().map_or(0, str::len)
        + ax.states.iter().map(|s| 1 + s.len()).sum::<usize>()
}

pub(crate) fn check_work(
    snapshot: &Snapshot,
    page: &PageCapture<'_>,
    lang: &str,
    max_actions: usize,
) -> Result<()> {
    let mut bytes = MAX_REFERENCED_BYTES;
    charge(
        &mut bytes,
        snapshot.nodes.len().saturating_mul(lang.len()),
        "octets référencés",
    )?;
    for table in &snapshot.tables {
        charge(&mut bytes, page.url.len(), "octets référencés")?;
        for row in &table.rows {
            for cell in row {
                if let Some(node) = snapshot.nodes.get(cell.node) {
                    charge(
                        &mut bytes,
                        node.selecteur.len()
                            + node.background_color.as_deref().map_or(0, str::len)
                            + node.font_weight.as_deref().map_or(0, str::len),
                        "octets référencés",
                    )?;
                }
            }
        }
    }

    let first_ax_sizes: Vec<_> = snapshot
        .first_ax_by_node()
        .into_iter()
        .map(|ax| ax.map_or(0, ax_size))
        .collect();
    for action in snapshot.actions.iter().take(max_actions) {
        if let Some(target) = snapshot.nodes.get(action.target) {
            charge(
                &mut bytes,
                target.text.len()
                    + target.aria_label.as_deref().map_or(0, str::len)
                    + target.selecteur.len()
                    + target.role.as_deref().map_or(0, str::len)
                    + target
                        .attrs
                        .values()
                        .map(|value| 1 + value.len())
                        .sum::<usize>()
                    + target.handlers.len()
                    + 2 * first_ax_sizes[action.target],
                "octets référencés",
            )?;
        }
        for &index in &action.produced {
            if let Some(node) = snapshot.nodes.get(index) {
                charge(
                    &mut bytes,
                    node.text.len()
                        + node.selecteur.len()
                        + node.role.as_deref().map_or(0, str::len)
                        + node.aria_live.as_deref().map_or(0, str::len)
                        + first_ax_sizes[index],
                    "octets référencés",
                )?;
            }
        }
    }

    let median = headings::median_body_size(&snapshot.nodes);
    let (mut boxes, mut visual_headings, mut repeated, mut landmarks) =
        (0usize, 0usize, 0usize, 0usize);
    for node in &snapshot.nodes {
        if node.bbox.is_none() {
            continue;
        }
        if node.is_landmark() {
            landmarks += 1;
        }
        if node.is_visible() && node.has_text() {
            boxes += 1;
            if headings::is_visual_heading(node, median).is_some() {
                visual_headings += 1;
            }
            if node.repeat_count >= 2 {
                repeated += 1;
            }
        }
    }
    let mut geometry = MAX_GEOMETRY_CHECKS;
    charge(
        &mut geometry,
        visual_headings.saturating_mul(boxes),
        "comparaisons géométriques",
    )?;
    charge(
        &mut geometry,
        repeated.saturating_mul(landmarks),
        "comparaisons géométriques",
    )
}
