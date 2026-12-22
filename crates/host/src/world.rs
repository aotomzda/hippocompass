//! Logical scene records and the 2D world-space convention.
//!
//! `WorldSpace` is only the coordinate convention: y-down, one world unit equals one logical
//! point at zoom 1, fixed origin `(0, 0)`. It is not a container or a transform.
//!
//! `World` is the host-owned runtime record referenced by `EditorScene` by id rather than
//! owned by it. In Milestone 1 it may optionally hold one mounted content unit (a hosted
//! PsychoScript VM); with no tool mounted it stays empty (no content VM) while the separate
//! default invisible workspace controller owns wheel policy, and the native view emits only the
//! viewport, background, and grid layers.

use std::fmt;

use crate::content::ContentUnit;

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
/// The world record is not a scene node or coordinate frame: it holds the optional mounted
/// content unit (`None` for the empty workspace). `EditorScene` only references its id.
pub struct World {
    id: WorldId,
    content: Option<ContentUnit>,
}

impl fmt::Debug for World {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("World")
            .field("id", &self.id)
            .field("has_content", &self.has_content())
            .finish()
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

    /// A new empty world with `FIRST_ID`.
    pub fn empty() -> Self {
        Self {
            id: Self::FIRST_ID,
            content: None,
        }
    }

    /// A new empty world with an explicit id.
    pub fn with_id(id: WorldId) -> Self {
        Self { id, content: None }
    }

    /// This world's stable id.
    pub fn id(&self) -> WorldId {
        self.id
    }

    /// Whether no content unit is mounted in the world.
    pub fn is_empty(&self) -> bool {
        self.content.is_none()
    }

    /// Whether a content unit is mounted in the world.
    pub fn has_content(&self) -> bool {
        self.content.is_some()
    }

    /// The mounted content unit, if any.
    pub fn content(&self) -> Option<&ContentUnit> {
        self.content.as_ref()
    }

    /// Mount `content`, unmounting any previously mounted unit first (which invokes its
    /// optional `exit` export). Returns the previous unit, if any.
    pub fn mount_content(&mut self, content: ContentUnit) -> Option<ContentUnit> {
        let old = self.content.replace(content);
        if let Some(old) = &old {
            old.unmount();
        }
        old
    }

    /// Unmount and return the mounted content unit, invoking its optional `exit` export.
    pub fn unmount_content(&mut self) -> Option<ContentUnit> {
        let old = self.content.take();
        if let Some(old) = &old {
            old.unmount();
        }
        old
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
