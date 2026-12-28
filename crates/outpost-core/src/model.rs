use std::collections::BTreeMap;

use crate::{LayoutError, Point, Rect, TileTree};

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct WorkspaceId(pub u32);

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct WindowId(pub u64);

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct SurfaceId(pub u64);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LayoutMode {
    Tiled,
    Floating,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FocusPolicy {
    Click,
    Pointer,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum NewWindowPlacement {
    #[default]
    Efficient,
    Stacked,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum FloatingPlacement {
    #[default]
    Normal,
    Maximized,
    TopLeftQuarter,
    TopRightQuarter,
    LeftHalf,
    RightHalf,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorkspaceError {
    DuplicateWindow,
    UnknownWindow,
    UnknownSurface,
    InvalidGeometry,
    LayoutFull,
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct Window {
    floating: Rect,
    restore: Option<Rect>,
    placement: FloatingPlacement,
    minimized: bool,
    fullscreen: bool,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum RailEdge {
    #[default]
    Left,
    Right,
    Top,
    Bottom,
}
impl RailEdge {
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "left" => Some(Self::Left),
            "right" => Some(Self::Right),
            "top" => Some(Self::Top),
            "bottom" => Some(Self::Bottom),
            _ => None,
        }
    }
    pub const fn label(self) -> &'static str {
        match self {
            Self::Left => "left",
            Self::Right => "right",
            Self::Top => "top",
            Self::Bottom => "bottom",
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Workspace {
    id: WorkspaceId,
    name: String,
    output: Rect,
    rail_width: i32,
    rail_edge: RailEdge,
    layout_mode: LayoutMode,
    focus_policy: FocusPolicy,
    new_window_placement: NewWindowPlacement,
    windows: BTreeMap<WindowId, Window>,
    stack: Vec<WindowId>,
    tiled: TileTree,
    focused: Option<WindowId>,
    preview: Option<WindowId>,
    popups: Vec<(SurfaceId, WindowId, Rect)>,
    overlays: Vec<(SurfaceId, Rect)>,
    modal_overlay_owners: BTreeMap<SurfaceId, SurfaceId>,
    modal: Option<(SurfaceId, Rect)>,
    revision: u64,
}

impl Workspace {
    pub fn new(id: WorkspaceId, name: impl Into<String>, output: Rect, rail_width: i32) -> Self {
        assert!(!output.is_empty(), "Workspace output must be nonempty");
        assert!(rail_width >= 0 && rail_width < output.width);
        Self {
            id,
            name: name.into(),
            output,
            rail_width,
            rail_edge: RailEdge::Left,
            layout_mode: LayoutMode::Floating,
            focus_policy: FocusPolicy::Pointer,
            new_window_placement: NewWindowPlacement::Efficient,
            windows: BTreeMap::new(),
            stack: Vec::new(),
            tiled: TileTree::default(),
            focused: None,
            preview: None,
            popups: Vec::new(),
            overlays: Vec::new(),
            modal_overlay_owners: BTreeMap::new(),
            modal: None,
            revision: 0,
        }
    }

    pub const fn id(&self) -> WorkspaceId {
        self.id
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn set_name(&mut self, name: impl Into<String>) {
        let name = name.into();
        if self.name == name {
            return;
        }
        self.name = name;
        self.revision = self.revision.wrapping_add(1);
    }

    pub const fn output(&self) -> Rect {
        self.output
    }

    pub const fn rail_edge(&self) -> RailEdge {
        self.rail_edge
    }
    pub fn rail_geometry(&self) -> Rect {
        let o = self.output;
        let n = self.rail_width.min(o.width.min(o.height).saturating_sub(1));
        match self.rail_edge {
            RailEdge::Left => Rect::new(o.x, o.y, n, o.height),
            RailEdge::Right => Rect::new(o.x + o.width - n, o.y, n, o.height),
            RailEdge::Top => Rect::new(o.x, o.y, o.width, n),
            RailEdge::Bottom => Rect::new(o.x, o.y + o.height - n, o.width, n),
        }
    }
    pub fn work_area(&self) -> Rect {
        let o = self.output;
        let r = self.rail_geometry();
        match self.rail_edge {
            RailEdge::Left => Rect::new(o.x + r.width, o.y, o.width - r.width, o.height),
            RailEdge::Right => Rect::new(o.x, o.y, o.width - r.width, o.height),
            RailEdge::Top => Rect::new(o.x, o.y + r.height, o.width, o.height - r.height),
            RailEdge::Bottom => Rect::new(o.x, o.y, o.width, o.height - r.height),
        }
    }
    pub fn set_rail_width(&mut self, width: i32) {
        self.set_rail(self.rail_edge, width);
    }
    pub fn set_rail(&mut self, edge: RailEdge, width: i32) {
        assert!(width >= 0);
        if self.rail_width == width && self.rail_edge == edge {
            return;
        }
        self.rail_width = width;
        self.rail_edge = edge;
        let work = self.work_area();
        for window in self.windows.values_mut() {
            window.floating = match window.placement {
                FloatingPlacement::Normal => window.floating.clamp_within(work),
                placement => floating_placement_geometry(work, placement),
            };
            window.restore = window.restore.map(|r| r.clamp_within(work));
        }
        self.bump();
    }

    pub fn resize_output(&mut self, output: Rect) {
        assert!(!output.is_empty(), "Workspace output must be nonempty");

        if self.output == output {
            return;
        }
        self.output = output;
        let work_area = self.work_area();
        for window in self.windows.values_mut() {
            window.floating = match window.placement {
                FloatingPlacement::Normal => window.floating.clamp_within(work_area),
                placement => floating_placement_geometry(work_area, placement),
            };
            window.restore = window
                .restore
                .map(|restore| restore.clamp_within(work_area));
        }
        self.popups
            .iter_mut()
            .for_each(|(_, _, geometry)| *geometry = geometry.clamp_within(work_area));
        self.overlays
            .iter_mut()
            .for_each(|(_, geometry)| *geometry = geometry.clamp_within(output));
        if let Some((_, geometry)) = self.modal.as_mut() {
            *geometry = geometry.clamp_within(work_area);
        }
        self.bump();
    }

    pub const fn revision(&self) -> u64 {
        self.revision
    }

    pub fn mark_content_changed(&mut self) {
        self.bump();
    }

    pub const fn layout_mode(&self) -> LayoutMode {
        self.layout_mode
    }

    pub const fn focus_policy(&self) -> FocusPolicy {
        self.focus_policy
    }

    pub const fn new_window_placement(&self) -> NewWindowPlacement {
        self.new_window_placement
    }

    pub const fn focused(&self) -> Option<WindowId> {
        self.focused
    }

    pub fn stack(&self) -> &[WindowId] {
        &self.stack
    }

    /// Presentation-only raise: never changes focus, stack, layout or minimized state.
    pub fn preview_window(&mut self, window: Option<WindowId>) -> Result<bool, WorkspaceError> {
        if window.is_some_and(|id| !self.windows.contains_key(&id)) {
            return Err(WorkspaceError::UnknownWindow);
        }
        if self.preview == window {
            return Ok(false);
        }
        self.preview = window;
        self.bump();
        Ok(true)
    }

    pub fn previewed_window(&self) -> Option<WindowId> {
        self.preview
    }

    pub fn map_window(&mut self, id: WindowId, floating: Rect) -> Result<(), WorkspaceError> {
        if self.windows.contains_key(&id) {
            return Err(WorkspaceError::DuplicateWindow);
        }
        if floating.is_empty() {
            return Err(WorkspaceError::InvalidGeometry);
        }
        let floating = self.place_new_window(floating);
        self.tiled
            .insert(id, self.work_area())
            .map_err(map_layout_error)?;
        self.windows.insert(
            id,
            Window {
                floating,
                restore: None,
                placement: FloatingPlacement::Normal,
                minimized: false,
                fullscreen: false,
            },
        );
        self.stack.push(id);
        self.focused = Some(id);
        self.bump();
        Ok(())
    }

    pub fn unmap_window(&mut self, id: WindowId) -> Result<(), WorkspaceError> {
        if self.windows.remove(&id).is_none() {
            return Err(WorkspaceError::UnknownWindow);
        }
        self.tiled.remove(id).map_err(map_layout_error)?;
        self.stack.retain(|window| *window != id);
        if self.preview == Some(id) {
            self.preview = None;
        }
        self.popups.retain(|(_, owner, _)| *owner != id);
        if self.focused == Some(id) {
            self.focused = self.stack.last().copied();
        }
        self.bump();
        Ok(())
    }

    pub fn set_layout_mode(&mut self, mode: LayoutMode) {
        if self.layout_mode != mode {
            self.layout_mode = mode;
            self.bump();
        }
    }

    pub fn set_focus_policy(&mut self, policy: FocusPolicy) {
        if self.focus_policy != policy {
            self.focus_policy = policy;
            self.bump();
        }
    }

    pub fn set_new_window_placement(&mut self, placement: NewWindowPlacement) {
        if self.new_window_placement != placement {
            self.new_window_placement = placement;
            self.bump();
        }
    }

    pub fn set_floating_geometry(
        &mut self,
        id: WindowId,
        geometry: Rect,
    ) -> Result<(), WorkspaceError> {
        if geometry.is_empty() {
            return Err(WorkspaceError::InvalidGeometry);
        }
        let work_area = self.work_area();
        let window = self
            .windows
            .get_mut(&id)
            .ok_or(WorkspaceError::UnknownWindow)?;
        window.floating = geometry.clamp_within(work_area);
        window.restore = None;
        window.placement = FloatingPlacement::Normal;
        self.bump();
        Ok(())
    }

    pub fn set_floating_placement(
        &mut self,
        id: WindowId,
        placement: FloatingPlacement,
    ) -> Result<(), WorkspaceError> {
        let work_area = self.work_area();
        let window = self
            .windows
            .get_mut(&id)
            .ok_or(WorkspaceError::UnknownWindow)?;
        if placement == FloatingPlacement::Normal {
            if let Some(restore) = window.restore.take() {
                window.floating = restore.clamp_within(work_area);
            }
            window.placement = FloatingPlacement::Normal;
        } else {
            if window.placement == FloatingPlacement::Normal {
                window.restore = Some(window.floating);
            }
            window.floating = floating_placement_geometry(work_area, placement);
            window.placement = placement;
        }
        self.bump();
        Ok(())
    }

    pub fn floating_placement(&self, id: WindowId) -> Option<FloatingPlacement> {
        self.windows.get(&id).map(|window| window.placement)
    }

    /// Fullscreen uses the same scene geometry while retaining the underlying
    /// floating placement and tile tree for restoration.
    pub fn is_fullscreen(&self, id: WindowId) -> bool {
        self.windows
            .get(&id)
            .is_some_and(|window| window.fullscreen)
    }

    pub fn set_fullscreen(&mut self, id: WindowId, fullscreen: bool) -> Result<(), WorkspaceError> {
        let window = self
            .windows
            .get_mut(&id)
            .ok_or(WorkspaceError::UnknownWindow)?;
        if window.fullscreen != fullscreen {
            window.fullscreen = fullscreen;
            if fullscreen {
                self.raise(id);
            }
            self.bump();
        }
        Ok(())
    }

    pub fn is_minimized(&self, id: WindowId) -> Option<bool> {
        self.windows.get(&id).map(|window| window.minimized)
    }

    pub fn set_minimized(&mut self, id: WindowId, minimized: bool) -> Result<(), WorkspaceError> {
        let window = self
            .windows
            .get_mut(&id)
            .ok_or(WorkspaceError::UnknownWindow)?;
        if window.minimized == minimized {
            return Ok(());
        }
        window.minimized = minimized;
        if minimized {
            self.popups.retain(|(_, owner, _)| *owner != id);
            if self.focused == Some(id) {
                self.focused = self.stack.iter().rev().copied().find(|candidate| {
                    self.windows
                        .get(candidate)
                        .is_some_and(|window| !window.minimized)
                });
            }
        } else {
            self.focused = Some(id);
            if self.layout_mode == LayoutMode::Floating {
                self.raise(id);
            }
        }
        self.bump();
        Ok(())
    }

    pub fn has_visible_windows(&self) -> bool {
        self.preview.is_some() || self.windows.values().any(|window| !window.minimized)
    }

    pub fn swap_tiled(&mut self, first: WindowId, second: WindowId) -> Result<(), WorkspaceError> {
        self.tiled.swap(first, second).map_err(map_layout_error)?;
        self.bump();
        Ok(())
    }

    pub fn click_window(&mut self, id: WindowId) -> Result<(), WorkspaceError> {
        if !self.windows.contains_key(&id) {
            return Err(WorkspaceError::UnknownWindow);
        }
        self.preview = None;
        self.focused = Some(id);
        if self.layout_mode == LayoutMode::Floating {
            self.raise(id);
        }
        self.bump();
        Ok(())
    }

    pub fn pointer_enter(&mut self, id: WindowId) -> Result<(), WorkspaceError> {
        if !self.windows.contains_key(&id) {
            return Err(WorkspaceError::UnknownWindow);
        }
        if self.focus_policy == FocusPolicy::Pointer && self.focused != Some(id) {
            self.focused = Some(id);
            self.bump();
        }
        Ok(())
    }

    pub fn add_popup(
        &mut self,
        surface: SurfaceId,
        owner: WindowId,
        geometry: Rect,
    ) -> Result<(), WorkspaceError> {
        if !self.windows.contains_key(&owner) {
            return Err(WorkspaceError::UnknownWindow);
        }
        self.popups.push((surface, owner, geometry));
        self.bump();
        Ok(())
    }

    pub fn update_popup(
        &mut self,
        surface: SurfaceId,
        geometry: Rect,
    ) -> Result<(), WorkspaceError> {
        let Some((_, _, current)) = self
            .popups
            .iter_mut()
            .find(|(candidate, _, _)| *candidate == surface)
        else {
            return Err(WorkspaceError::UnknownSurface);
        };
        if *current != geometry {
            *current = geometry;
            self.bump();
        }
        Ok(())
    }

    pub fn remove_popup(&mut self, surface: SurfaceId) -> Result<(), WorkspaceError> {
        let previous_len = self.popups.len();
        self.popups
            .retain(|(candidate, _, _)| *candidate != surface);
        if self.popups.len() == previous_len {
            return Err(WorkspaceError::UnknownSurface);
        }
        self.bump();
        Ok(())
    }

    pub fn add_overlay(&mut self, surface: SurfaceId, geometry: Rect) {
        self.overlays.push((surface, geometry));
        self.bump();
    }

    pub fn add_modal_overlay(&mut self, surface: SurfaceId, owner: SurfaceId, geometry: Rect) {
        self.modal_overlay_owners.insert(surface, owner);
        self.add_overlay(surface, geometry);
    }

    pub(crate) fn overlay_modal_owner(&self, surface: SurfaceId) -> Option<SurfaceId> {
        self.modal_overlay_owners.get(&surface).copied()
    }

    pub fn update_overlay(
        &mut self,
        surface: SurfaceId,
        geometry: Rect,
    ) -> Result<(), WorkspaceError> {
        let Some((_, current)) = self
            .overlays
            .iter_mut()
            .find(|(candidate, _)| *candidate == surface)
        else {
            return Err(WorkspaceError::UnknownSurface);
        };
        if *current != geometry {
            *current = geometry;
            self.bump();
        }
        Ok(())
    }

    pub fn remove_overlay(&mut self, surface: SurfaceId) -> Result<(), WorkspaceError> {
        self.modal_overlay_owners.remove(&surface);
        let previous_len = self.overlays.len();
        self.overlays.retain(|(candidate, _)| *candidate != surface);
        if self.overlays.len() == previous_len {
            return Err(WorkspaceError::UnknownSurface);
        }
        self.bump();
        Ok(())
    }

    pub fn set_modal(&mut self, modal: Option<(SurfaceId, Rect)>) {
        if self.modal != modal {
            self.modal = modal;
            self.bump();
        }
    }

    pub fn window_geometry(&self, id: WindowId) -> Option<Rect> {
        if self.windows.get(&id)?.minimized {
            return (self.preview == Some(id)).then(|| self.windows[&id].floating);
        }
        if self.is_fullscreen(id) {
            return Some(self.output);
        }
        match self.layout_mode {
            LayoutMode::Tiled => self
                .tiled
                .layout_visible(self.work_area(), |window| {
                    self.windows
                        .get(&window)
                        .is_some_and(|window| !window.minimized)
                })
                .into_iter()
                .find_map(|(window, geometry)| (window == id).then_some(geometry)),
            LayoutMode::Floating => Some(self.windows.get(&id)?.floating),
        }
    }

    pub fn window_at(&self, point: Point) -> Option<WindowId> {
        self.scene_plan()
            .hit_test(point)
            .and_then(|target| match target {
                crate::SceneTarget::Client(id) => Some(id),
                crate::SceneTarget::Popup { owner, .. } => Some(owner),
                _ => None,
            })
    }

    pub(crate) fn window_geometries(&self) -> BTreeMap<WindowId, Rect> {
        self.stack
            .iter()
            .filter_map(|id| self.window_geometry(*id).map(|rect| (*id, rect)))
            .collect()
    }

    pub(crate) fn popups(&self) -> &[(SurfaceId, WindowId, Rect)] {
        &self.popups
    }

    pub(crate) fn overlays(&self) -> &[(SurfaceId, Rect)] {
        &self.overlays
    }

    pub const fn modal(&self) -> Option<(SurfaceId, Rect)> {
        self.modal
    }

    fn raise(&mut self, id: WindowId) {
        self.stack.retain(|window| *window != id);
        self.stack.push(id);
    }

    fn place_new_window(&self, requested: Rect) -> Rect {
        let work_area = self.work_area();
        let requested = requested.clamp_within(work_area);
        let visible = self
            .windows
            .values()
            .filter(|window| !window.minimized)
            .map(|window| window.floating)
            .collect::<Vec<_>>();
        match self.new_window_placement {
            NewWindowPlacement::Efficient => {
                efficient_window_geometry(work_area, requested, &visible)
            }
            NewWindowPlacement::Stacked => {
                stacked_window_geometry(work_area, requested, visible.len())
            }
        }
    }

    fn bump(&mut self) {
        self.revision += 1;
    }
}

fn efficient_window_geometry(work_area: Rect, requested: Rect, existing: &[Rect]) -> Rect {
    if existing.is_empty() {
        return requested;
    }
    let mut xs = vec![
        work_area.x,
        requested.x,
        work_area.right() - requested.width,
    ];
    let mut ys = vec![
        work_area.y,
        requested.y,
        work_area.bottom() - requested.height,
    ];
    for geometry in existing {
        xs.extend([
            geometry.x - requested.width,
            geometry.x,
            geometry.right() - requested.width,
            geometry.right(),
        ]);
        ys.extend([
            geometry.y - requested.height,
            geometry.y,
            geometry.bottom() - requested.height,
            geometry.bottom(),
        ]);
    }
    xs.iter_mut()
        .for_each(|x| *x = (*x).clamp(work_area.x, work_area.right() - requested.width));
    ys.iter_mut()
        .for_each(|y| *y = (*y).clamp(work_area.y, work_area.bottom() - requested.height));
    xs.sort_unstable();
    xs.dedup();
    ys.sort_unstable();
    ys.dedup();

    xs.into_iter()
        .flat_map(|x| {
            ys.iter()
                .copied()
                .map(move |y| Rect::new(x, y, requested.width, requested.height))
        })
        .min_by_key(|candidate| {
            let overlaps = existing
                .iter()
                .map(|geometry| overlap_area(*candidate, *geometry))
                .collect::<Vec<_>>();
            let total = overlaps.iter().sum::<i64>();
            let largest = overlaps.into_iter().max().unwrap_or(0);
            let distance = i64::from((candidate.x - requested.x).abs())
                + i64::from((candidate.y - requested.y).abs());
            (total, largest, distance, candidate.y, candidate.x)
        })
        .unwrap_or(requested)
}

fn stacked_window_geometry(work_area: Rect, requested: Rect, visible_count: usize) -> Rect {
    const CASCADE_OFFSET: i32 = 36;
    const CASCADE_STEPS: usize = 6;
    let step = i32::try_from(visible_count % CASCADE_STEPS).unwrap_or(0);
    Rect::new(
        requested.x + step * CASCADE_OFFSET,
        requested.y + step * CASCADE_OFFSET,
        requested.width,
        requested.height,
    )
    .clamp_within(work_area)
}

fn overlap_area(first: Rect, second: Rect) -> i64 {
    let width = (first.right().min(second.right()) - first.x.max(second.x)).max(0);
    let height = (first.bottom().min(second.bottom()) - first.y.max(second.y)).max(0);
    i64::from(width) * i64::from(height)
}

fn map_layout_error(error: LayoutError) -> WorkspaceError {
    match error {
        LayoutError::DuplicateWindow => WorkspaceError::DuplicateWindow,
        LayoutError::UnknownWindow => WorkspaceError::UnknownWindow,
        LayoutError::NoSpace => WorkspaceError::LayoutFull,
    }
}

fn floating_placement_geometry(work_area: Rect, placement: FloatingPlacement) -> Rect {
    match placement {
        FloatingPlacement::Normal | FloatingPlacement::Maximized => work_area,
        FloatingPlacement::TopLeftQuarter => Rect::new(
            work_area.x,
            work_area.y,
            work_area.width / 2,
            work_area.height / 2,
        ),
        FloatingPlacement::TopRightQuarter => {
            let left_width = work_area.width / 2;
            Rect::new(
                work_area.x + left_width,
                work_area.y,
                work_area.width - left_width,
                work_area.height / 2,
            )
        }
        FloatingPlacement::LeftHalf => Rect::new(
            work_area.x,
            work_area.y,
            work_area.width / 2,
            work_area.height,
        ),
        FloatingPlacement::RightHalf => {
            let left_width = work_area.width / 2;
            Rect::new(
                work_area.x + left_width,
                work_area.y,
                work_area.width - left_width,
                work_area.height,
            )
        }
    }
}
