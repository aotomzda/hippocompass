//! Logical scene records and the 2D world-space convention.
//!
//! `WorldSpace` is only the coordinate convention: y-down, one world unit equals one logical
//! point at zoom 1, fixed origin `(0, 0)`. It is not a container or a transform.
//!
//! `World` is a host-owned runtime record that Task 2 will extend with an optional content
//! unit. In M1 it is deliberately empty. `EditorScene` references the world by id rather than
//! owning it, so the logical scene and the content runtime stay separate records.

/// 2D world-space coordinate convention (not a coordinate frame or scene node).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WorldSpace;

impl WorldSpace {
    /// World y increases downward, matching viewport-local screen y.
    pub const Y_DOWN: bool = true;
    /// One world unit is one logical point at zoom 1.
    pub const POINTS_PER_UNIT: f32 = 1.0;
    /// The world origin is fixed at `(0, 0)`.
    pub const ORIGIN: [f32; 2] = [0.0, 0.0];
}

/// Stable identity of a host `World` record.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct WorldId(pub u64);

/// Host-owned runtime record for world content.
///
/// Task 1 keeps this empty: no mounted content unit, no placeholder elements. Task 2 adds an
/// optional content unit here without turning `World` into a coordinate frame.
#[derive(Clone, Debug)]
pub struct World {
    id: WorldId,
    // Task 2: optional content unit mounts here.
}

impl Default for World {
    fn default() -> Self {
        Self::empty()
    }
}

impl World {
    /// Identity of the first empty world created by `State`.
    pub const FIRST_ID: WorldId = WorldId(1);

    /// A new empty world with `FIRST_ID`.
    pub fn empty() -> Self {
        Self { id: Self::FIRST_ID }
    }

    /// A new empty world with an explicit id.
    pub fn with_id(id: WorldId) -> Self {
        Self { id }
    }

    /// This world's stable id.
    pub fn id(&self) -> WorldId {
        self.id
    }

    /// Whether no content is mounted in the world (always true in M1).
    pub fn is_empty(&self) -> bool {
        true
    }

    /// Whether any content is mounted in the world (always false in M1).
    pub fn has_content(&self) -> bool {
        !self.is_empty()
    }
}

/// Logical editor scene: a reference to the host world record.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EditorScene {
    world: WorldId,
}

impl EditorScene {
    /// Reference `world` from the scene.
    pub fn new(world: WorldId) -> Self {
        Self { world }
    }

    /// The world record id this scene renders.
    pub fn world(&self) -> WorldId {
        self.world
    }
}
