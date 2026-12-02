use std::sync::{Arc, Mutex};

use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Logical, Rectangle};
use smithay::wayland::background_effect::{
    self, BackgroundEffectSurfaceCachedState, ExtBackgroundEffectHandler,
};
use smithay::wayland::compositor::{
    add_post_commit_hook, with_states, RectangleKind, RegionAttributes, SurfaceData,
};

use crate::niri::State;
use crate::utils::region::region_to_non_overlapping_rects;

/// Per-surface cache for processed blur region (non-overlapping rects).
#[derive(Default)]
struct CachedBlurRegionUserData(Mutex<CachedBlurRegionInner>);

#[derive(Default)]
struct CachedBlurRegionInner {
    /// Whether a region change is pending to be committed.
    pending_dirty: bool,
    /// Whether the region must be recomputed.
    dirty: bool,
    /// Whether the post-commit hook has been registered for this surface.
    hook_registered: bool,
    /// The blur region of the last applied commit, as plain values (`None` = no blur region).
    ///
    /// `pending_dirty` is set when the request arrives, but a commit made before it can still be
    /// waiting in the transaction queue (e.g. on a dmabuf blocker). That commit's post-commit hook then
    /// consumes `pending_dirty` and the region is recomputed from the old state; the commit that really
    /// carries the new region then finds nothing pending, and the old blur stays on screen until the next
    /// region change. Comparing what each applied commit carries catches it.
    applied: Option<Vec<(bool, Rectangle<i32, Logical>)>>,
    /// Cached non-overlapping rects in surface-local coordinates.
    ///
    /// `None` means there's no blur region.
    rects: Option<Arc<Vec<Rectangle<i32, Logical>>>>,
}

/// Gets the cached blur region for a surface, lazily recomputing if dirty.
pub fn get_cached_blur_region(states: &SurfaceData) -> Option<Arc<Vec<Rectangle<i32, Logical>>>> {
    let cache = states
        .data_map
        .get_or_insert_threadsafe(CachedBlurRegionUserData::default);
    let mut guard = cache.0.lock().unwrap();

    if guard.dirty {
        guard.dirty = false;
        recompute_blur_region(states, &mut guard);
    }

    guard.rects.clone()
}

fn recompute_blur_region(states: &SurfaceData, inner: &mut CachedBlurRegionInner) {
    let cached = &states.cached_state;

    let rects = if let Some(arc) = &mut inner.rects {
        if Arc::strong_count(arc) > 1 {
            debug!("cloning rects due to non-unique reference");
        }
        arc
    } else {
        inner.rects.insert(Arc::new(Vec::new()))
    };
    let rects = Arc::make_mut(rects);

    if cached.has::<BackgroundEffectSurfaceCachedState>() {
        let mut guard = cached.get::<BackgroundEffectSurfaceCachedState>();
        if let Some(region) = &guard.current().blur_region {
            region_to_non_overlapping_rects(region, rects);
        } else {
            inner.rects = None;
        }
        return;
    }

    inner.rects = None;
}

/// Records the blur region of the surface's current (applied) state in `inner.applied` and returns
/// whether it differs from the one recorded before. Allocates only when it changed: the hook runs on
/// every commit, and an animating surface commits every frame.
fn note_applied_blur_region(states: &SurfaceData, inner: &mut CachedBlurRegionInner) -> bool {
    let cached = &states.cached_state;
    if !cached.has::<BackgroundEffectSurfaceCachedState>() {
        return inner.applied.take().is_some();
    }
    let mut guard = cached.get::<BackgroundEffectSurfaceCachedState>();
    let current = guard.current().blur_region.as_ref();
    let same = match (&inner.applied, current) {
        (None, None) => true,
        (Some(applied), Some(region)) => {
            applied.len() == region.rects.len()
                && applied.iter().zip(&region.rects).all(|((add, a), (kind, b))| {
                    *add == matches!(kind, RectangleKind::Add) && a == b
                })
        }
        _ => false,
    };
    if !same {
        inner.applied = current.map(|region| {
            region
                .rects
                .iter()
                .map(|(kind, rect)| (matches!(kind, RectangleKind::Add), *rect))
                .collect()
        });
    }
    !same
}

fn mark_blur_region_pending_dirty(wl_surface: &WlSurface) {
    let register_hook = with_states(wl_surface, |states| {
        let cache = states
            .data_map
            .get_or_insert_threadsafe(CachedBlurRegionUserData::default);
        let mut guard = cache.0.lock().unwrap();
        guard.pending_dirty = true;

        if guard.hook_registered {
            false
        } else {
            guard.hook_registered = true;
            true
        }
    });

    if register_hook {
        add_post_commit_hook::<State, _>(wl_surface, |_state, _dh, surface| {
            with_states(surface, |states| {
                if let Some(cache) = states.data_map.get::<CachedBlurRegionUserData>() {
                    let mut guard = cache.0.lock().unwrap();
                    let changed = note_applied_blur_region(states, &mut guard);
                    if guard.pending_dirty || changed {
                        guard.pending_dirty = false;
                        guard.dirty = true;

                        crate::render_helpers::background_effect::damage_surface(states);
                    }
                } else {
                    error!("unexpected missing CachedBlurRegionUserData");
                }
            });
        });
    }
}

impl ExtBackgroundEffectHandler for State {
    fn capabilities(&self) -> background_effect::Capability {
        background_effect::Capability::Blur
    }

    fn set_blur_region(&mut self, wl_surface: WlSurface, _region: RegionAttributes) {
        mark_blur_region_pending_dirty(&wl_surface);
    }

    fn unset_blur_region(&mut self, wl_surface: WlSurface) {
        mark_blur_region_pending_dirty(&wl_surface);
    }
}
