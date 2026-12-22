//! Logical world record and the 2D world-space convention.
//!
//! `WorldSpace` is only the coordinate convention: y-down, one world unit equals one logical
//! point at zoom 1, fixed origin `(0, 0)`. It is not a container or a transform.
//!
//! `World` is the host-owned runtime record referenced by `RootScene` by id rather than
//! owned by it. It is not a scene node or coordinate frame and it does not own content: mounted
//! content lives in a `Content` node in the always-present `RootScene` tree (`scene`). With
//! no tool mounted there is no content node/VM and the RootScene holds only its default native
//! nodes (Camera, Background, Grid).

use std::fmt;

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

/// Host-owned runtime record for the world referenced by `RootScene`.
///
/// The record is id-only and owns no content or scene nodes; `RootScene` references its id.
pub struct World {
    id: WorldId,
}

impl fmt::Debug for World {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("World").field("id", &self.id).finish()
    }
}

impl Default for World {
    fn default() -> Self {
        Self::empty()
    }
}

impl World {
    /// Identity of the first empty world created by `State`.
    pub const FIRST_ID: WorldId = WorldId(1);

    /// A new embedded world with `FIRST_ID`.
    pub fn empty() -> Self {
        Self { id: Self::FIRST_ID }
    }

    /// A new embedded world with an explicit id.
    pub fn with_id(id: WorldId) -> Self {
        Self { id }
    }

    /// This world's stable id.
    pub fn id(&self) -> WorldId {
        self.id
    }
}
