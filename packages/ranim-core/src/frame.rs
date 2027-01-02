//! Typed CPU frame data transported from evaluation to extraction.
//!
//! [`EvaluatedFrame`] uses a Structure-of-Arrays (SoA) layout:
//!
//! - [`EvaluatedFrame::entities`] is the single source of truth for which
//!   logical entities exist in the frame and their painter's order (`order`).
//! - Typed columns ([`EvaluatedFrame::column`]) hold per-component entries
//!   keyed by [`FrameItemId`], allowing multiple parallel components (for
//!   example a geometry payload and a [`WorldTransform`](crate::lower::WorldTransform))
//!   to attach to the same logical entity.

use std::{
    any::{Any, TypeId},
    collections::HashMap,
};

use bevy_ecs::prelude::Resource;

/// Deterministic logical entity identity: `(source_id, part_or_nested_hash)`.
///
/// Top-level leaves use sequential `part` values (`< 1 << 63`); nested items
/// produced via [`LowerContext::with_id`](crate::lower::LowerContext::with_id)
/// set [`NESTED_ID_MASK`](crate::lower::NESTED_ID_MASK) in the high bit.
pub type FrameItemId = (usize, u64);

/// A logical entity present in an [`EvaluatedFrame`] together with its
/// painter's order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrameEntity {
    /// Deterministic identity of this entity within the frame.
    pub id: FrameItemId,
    /// Zero-based global painter's order assigned when spawned.
    pub order: usize,
}

/// Type-erased metadata for one component entry in an [`EvaluatedFrame`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ColumnEntryMetadata {
    /// Logical entity owning this component.
    pub id: FrameItemId,
    /// Concrete `TypeId` of the stored component.
    pub type_id: TypeId,
    /// Concrete `std::any::type_name` for diagnostics and inspection.
    pub type_name: &'static str,
}

trait ErasedColumn: Any + Send + Sync {
    fn clear(&mut self);
    fn len(&self) -> usize;
    fn entry_metadata(&self, index: usize) -> ColumnEntryMetadata;
    fn append_from(&mut self, other: Box<dyn ErasedColumn>);
}

struct TypedColumn<C> {
    entries: Vec<(FrameItemId, C)>,
}

impl<C> Default for TypedColumn<C> {
    fn default() -> Self {
        Self {
            entries: Vec::new(),
        }
    }
}

impl<C: Send + Sync + 'static> ErasedColumn for TypedColumn<C> {
    fn clear(&mut self) {
        self.entries.clear();
    }

    fn len(&self) -> usize {
        self.entries.len()
    }

    fn entry_metadata(&self, index: usize) -> ColumnEntryMetadata {
        ColumnEntryMetadata {
            id: self.entries[index].0,
            type_id: TypeId::of::<C>(),
            type_name: std::any::type_name::<C>(),
        }
    }

    fn append_from(&mut self, other: Box<dyn ErasedColumn>) {
        let other: Box<dyn Any> = other;
        let mut other = other
            .downcast::<TypedColumn<C>>()
            .expect("frame column type must match its TypeId");
        self.entries.append(&mut other.entries);
    }
}

/// Handle for attaching one or more typed components to a single spawned
/// logical entity in an [`EvaluatedFrame`].
pub struct LeafEmitter<'a> {
    frame: &'a mut EvaluatedFrame,
    id: FrameItemId,
}

impl LeafEmitter<'_> {
    /// The [`FrameItemId`] of the logical entity being populated.
    pub fn id(&self) -> FrameItemId {
        self.id
    }

    /// Insert a component into the typed column for `C` on this logical entity.
    pub fn insert<C: Send + Sync + 'static>(&mut self, component: C) {
        self.frame.insert_component(self.id, component);
    }
}

/// A Structure-of-Arrays (SoA) evaluated frame reused across scene samples.
///
/// Lowering writes logical entities via [`Self::spawn`] and attaches typed
/// components through [`LeafEmitter::insert`]. Extraction reads the entity
/// roster with [`Self::entities`] and each component column with
/// [`Self::column`].
#[derive(Resource, Default)]
pub struct EvaluatedFrame {
    entities: Vec<FrameEntity>,
    columns: HashMap<TypeId, Box<dyn ErasedColumn>>,
}

impl EvaluatedFrame {
    /// Create an empty frame.
    pub fn new() -> Self {
        Self::default()
    }

    /// Return the total number of logical entities in this frame.
    pub fn len(&self) -> usize {
        self.entities.len()
    }

    /// Return whether the frame contains no logical entities.
    pub fn is_empty(&self) -> bool {
        self.entities.is_empty()
    }

    /// Clear all entities and every existing component column while retaining
    /// all `Vec` capacities for zero-reallocation frame reuse.
    pub fn clear(&mut self) {
        self.entities.clear();
        for column in self.columns.values_mut() {
            column.clear();
        }
    }

    /// Register a new logical entity in painter's order and return a
    /// [`LeafEmitter`] for inserting its components.
    pub fn spawn(&mut self, id: FrameItemId) -> LeafEmitter<'_> {
        let order = self.entities.len();
        self.entities.push(FrameEntity { id, order });
        LeafEmitter { frame: self, id }
    }

    /// All logical entities present in this frame, in painter's order.
    pub fn entities(&self) -> &[FrameEntity] {
        &self.entities
    }

    /// Read all `(FrameItemId, C)` entries in column `C`, or an empty slice if
    /// no `C` components exist in this frame.
    pub fn column<C: 'static>(&self) -> &[(FrameItemId, C)] {
        let Some(column) = self.columns.get(&TypeId::of::<C>()) else {
            return &[];
        };
        let column: &dyn Any = column.as_ref();
        column
            .downcast_ref::<TypedColumn<C>>()
            .expect("frame column type must match its TypeId")
            .entries
            .as_slice()
    }

    /// Look up the component of type `C` attached to `id`, if present.
    pub fn get_component<C: 'static>(&self, id: FrameItemId) -> Option<&C> {
        self.column::<C>()
            .iter()
            .find(|(entry_id, _)| *entry_id == id)
            .map(|(_, value)| value)
    }

    /// Move all entities and typed columns from `other` into `self` without
    /// cloning, advancing entity `order` indices sequentially.
    pub fn append(&mut self, mut other: EvaluatedFrame) {
        let base_order = self.entities.len();
        self.entities.reserve(other.entities.len());
        for mut entity in other.entities.drain(..) {
            entity.order += base_order;
            self.entities.push(entity);
        }
        for (type_id, other_col) in other.columns {
            if other_col.len() == 0 {
                continue;
            }
            match self.columns.get_mut(&type_id) {
                Some(existing) => existing.append_from(other_col),
                None => {
                    self.columns.insert(type_id, other_col);
                }
            }
        }
    }

    /// Visit type-erased metadata for every component entry across all columns.
    ///
    /// Column iteration order is unspecified; correlate entries with
    /// [`Self::entities`] when painter's order is needed.
    pub fn column_metadata(&self) -> impl Iterator<Item = ColumnEntryMetadata> + '_ {
        self.columns
            .values()
            .flat_map(|col| (0..col.len()).map(move |idx| col.entry_metadata(idx)))
    }

    pub(crate) fn insert_component<C: Send + Sync + 'static>(
        &mut self,
        id: FrameItemId,
        component: C,
    ) {
        self.column_mut::<C>().push((id, component));
    }

    fn column_mut<C: Send + Sync + 'static>(&mut self) -> &mut Vec<(FrameItemId, C)> {
        let column = self
            .columns
            .entry(TypeId::of::<C>())
            .or_insert_with(|| Box::new(TypedColumn::<C>::default()));
        let column: &mut dyn Any = column.as_mut();
        &mut column
            .downcast_mut::<TypedColumn<C>>()
            .expect("frame column type must match its TypeId")
            .entries
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn soa_entities_and_columns_preserve_order_and_multi_components() {
        let mut frame = EvaluatedFrame::new();
        {
            let mut e0 = frame.spawn((0, 0));
            e0.insert(10_u32);
            e0.insert(String::from("tag"));
        }
        {
            let mut e1 = frame.spawn((1, 0));
            e1.insert(String::from("middle"));
        }
        {
            let mut e2 = frame.spawn((2, 0));
            e2.insert(20_u32);
        }

        assert_eq!(frame.len(), 3);
        assert!(!frame.is_empty());
        assert_eq!(
            frame.entities(),
            &[
                FrameEntity {
                    id: (0, 0),
                    order: 0
                },
                FrameEntity {
                    id: (1, 0),
                    order: 1
                },
                FrameEntity {
                    id: (2, 0),
                    order: 2
                },
            ]
        );
        assert_eq!(frame.column::<u32>(), &[((0, 0), 10), ((2, 0), 20)]);
        assert_eq!(
            frame.column::<String>(),
            &[
                ((0, 0), String::from("tag")),
                ((1, 0), String::from("middle"))
            ]
        );
    }

    #[test]
    fn clear_retains_entity_and_column_capacities() {
        fn col_capacity<C: 'static>(frame: &EvaluatedFrame) -> usize {
            let col: &dyn Any = frame.columns[&TypeId::of::<C>()].as_ref();
            col.downcast_ref::<TypedColumn<C>>()
                .unwrap()
                .entries
                .capacity()
        }

        let mut frame = EvaluatedFrame::new();
        for index in 0..32u64 {
            let mut leaf = frame.spawn((index as usize, 0));
            leaf.insert(index);
            leaf.insert(index.to_string());
        }
        let entities_cap = frame.entities.capacity();
        let num_cap = col_capacity::<u64>(&frame);
        let str_cap = col_capacity::<String>(&frame);

        frame.clear();

        assert!(frame.is_empty());
        assert_eq!(frame.len(), 0);
        assert_eq!(frame.entities.capacity(), entities_cap);
        assert_eq!(col_capacity::<u64>(&frame), num_cap);
        assert_eq!(col_capacity::<String>(&frame), str_cap);

        frame.spawn((0, 0)).insert(99_u64);
        assert_eq!(frame.entities()[0].order, 0);
        assert_eq!(frame.column::<u64>(), &[((0, 0), 99)]);
        assert_eq!(col_capacity::<u64>(&frame), num_cap);
    }

    #[test]
    fn missing_column_is_empty_and_frame_is_send_sync() {
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<EvaluatedFrame>();

        let mut frame = EvaluatedFrame::new();
        assert!(frame.column::<String>().is_empty());
        frame.spawn((0, 0)).insert(10_u32);
        assert!(frame.column::<String>().is_empty());
    }
}
