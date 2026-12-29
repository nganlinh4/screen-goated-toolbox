//! Per-stage shared caches, reusable scratch buffers, recycled pixel/cover pools, and a
//! single coalesced background veil builder so theme switches never stutter or spawn storms.

use super::aurora::AuroraScratch;
use super::canvas::{H, HY, build_sky_polar, shared};
use super::lake::LakeScratch;
use super::palette::Palette;
use super::scene::Stage;
use super::scene_init::{Layers, build_layers};
use super::veil::build_veil_map;
use eframe::egui::Color32;
use std::collections::HashMap;
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Condvar, Mutex};

const MAX_SPARE_BUFFERS: usize = 3;

pub(super) struct SkyPolar {
    pub ang: Vec<f32>,
    pub dist: Vec<f32>,
}

impl SkyPolar {
    fn new(w: usize) -> Self {
        let (ang, dist) = build_sky_polar(w, w as f32 * 0.5);
        Self { ang, dist }
    }
}

pub(super) struct SceneScratch {
    pub color: Vec<u32>,
    pub light: Vec<u32>,
    pub body: Vec<f32>,
    pub rim: Vec<f32>,
    pub aurora: AuroraScratch,
    pub lake: LakeScratch,
}

impl SceneScratch {
    fn new(w: usize) -> Self {
        Self {
            color: vec![0; w * H],
            light: vec![0; w * H],
            body: vec![0.0; w * HY],
            rim: vec![0.0; w * H],
            aurora: AuroraScratch::new(w),
            lake: LakeScratch::new(w),
        }
    }
}

struct VeilSlot {
    pending: Option<&'static Palette>,
    stop: bool,
}

struct VeilWorker {
    w: usize,
    slot: Arc<(Mutex<VeilSlot>, Condvar)>,
    rx: Receiver<(&'static str, Arc<Vec<f32>>)>,
    tx: mpsc::Sender<(&'static str, Arc<Vec<f32>>)>,
    spawned: bool,
    spawn_count: usize,
}

impl VeilWorker {
    fn new(w: usize) -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            w,
            slot: Arc::new((
                Mutex::new(VeilSlot {
                    pending: None,
                    stop: false,
                }),
                Condvar::new(),
            )),
            rx,
            tx,
            spawned: false,
            spawn_count: 0,
        }
    }

    fn request(&mut self, pal: &'static Palette) {
        let (lock, wake) = &*self.slot;
        if let Ok(mut guard) = lock.lock() {
            guard.pending = Some(pal);
            wake.notify_one();
        }
        if self.spawned {
            return;
        }
        self.spawned = true;
        self.spawn_count += 1;
        let w = self.w;
        let slot = Arc::clone(&self.slot);
        let tx = self.tx.clone();
        crate::bg_thread::spawn(move || {
            let (lock, wake) = &*slot;
            loop {
                let pal = {
                    let mut guard = match lock.lock() {
                        Ok(g) => g,
                        Err(err) => err.into_inner(),
                    };
                    while guard.pending.is_none() && !guard.stop {
                        guard = match wake.wait(guard) {
                            Ok(g) => g,
                            Err(err) => err.into_inner(),
                        };
                    }
                    if guard.stop {
                        return;
                    }
                    guard.pending.take()
                };
                if let Some(pal) = pal {
                    let map = Arc::new(build_veil_map(w, pal, shared()));
                    if tx.send((pal.name, map)).is_err() {
                        return;
                    }
                }
            }
        });
    }

    fn poll(&self, veils: &mut HashMap<&'static str, Arc<Vec<f32>>>) {
        while let Ok((name, map)) = self.rx.try_recv() {
            veils.entry(name).or_insert(map);
        }
    }
}

impl Drop for VeilWorker {
    fn drop(&mut self) {
        let (lock, wake) = &*self.slot;
        if let Ok(mut guard) = lock.lock() {
            guard.stop = true;
            wake.notify_one();
        }
    }
}

pub(super) struct StageCache {
    stage: Stage,
    sky_polar: Arc<SkyPolar>,
    layers: HashMap<&'static str, Arc<Layers>>,
    veils: HashMap<&'static str, Arc<Vec<f32>>>,
    veil_worker: VeilWorker,
    pub scratch: SceneScratch,
    pub wipe_scratch: Option<SceneScratch>,
    spare_pixels: Vec<Vec<Color32>>,
    spare_covers: Vec<Vec<f32>>,
}

impl StageCache {
    pub(super) fn new(stage: Stage) -> Self {
        let w = stage.w;
        Self {
            stage,
            sky_polar: Arc::new(SkyPolar::new(w)),
            layers: HashMap::with_capacity(10),
            veils: HashMap::with_capacity(10),
            veil_worker: VeilWorker::new(w),
            scratch: SceneScratch::new(w),
            wipe_scratch: None,
            spare_pixels: Vec::with_capacity(MAX_SPARE_BUFFERS),
            spare_covers: Vec::with_capacity(MAX_SPARE_BUFFERS),
        }
    }

    pub(super) fn ensure_wipe_scratch(&mut self) {
        if self.wipe_scratch.is_none() {
            self.wipe_scratch = Some(SceneScratch::new(self.stage.w));
        }
    }

    pub(super) fn layers(&mut self, pal: &'static Palette) -> Arc<Layers> {
        if let Some(cached) = self.layers.get(pal.name) {
            return Arc::clone(cached);
        }
        let built = Arc::new(build_layers(pal, self.stage, Arc::clone(&self.sky_polar)));
        self.layers.insert(pal.name, Arc::clone(&built));
        built
    }

    pub(super) fn cached_veil(&self, pal: &'static Palette) -> Option<Arc<Vec<f32>>> {
        self.veils.get(pal.name).map(Arc::clone)
    }

    pub(super) fn request_veil(&mut self, pal: &'static Palette) {
        if !self.veils.contains_key(pal.name) {
            self.veil_worker.request(pal);
        }
    }

    pub(super) fn poll_veils(&mut self) {
        self.veil_worker.poll(&mut self.veils);
    }

    pub(super) fn ensure_veil(&mut self, pal: &'static Palette) -> Arc<Vec<f32>> {
        self.poll_veils();
        if let Some(cached) = self.veils.get(pal.name) {
            return Arc::clone(cached);
        }
        let built = Arc::new(build_veil_map(self.stage.w, pal, shared()));
        self.veils.insert(pal.name, Arc::clone(&built));
        built
    }

    pub(super) fn take_pixels(&mut self) -> Vec<Color32> {
        if let Some(mut buf) = self.spare_pixels.pop() {
            buf.fill(Color32::TRANSPARENT);
            buf
        } else {
            vec![Color32::TRANSPARENT; self.stage.w * H]
        }
    }

    pub(super) fn take_cover(&mut self) -> Vec<f32> {
        if let Some(mut buf) = self.spare_covers.pop() {
            buf.fill(0.0);
            buf
        } else {
            vec![0.0; self.stage.w * H]
        }
    }

    pub(super) fn recycle(&mut self, pixels: Vec<Color32>, cover: Vec<f32>) {
        if self.spare_pixels.len() < MAX_SPARE_BUFFERS {
            self.spare_pixels.push(pixels);
        }
        if self.spare_covers.len() < MAX_SPARE_BUFFERS {
            self.spare_covers.push(cover);
        }
    }

    #[cfg(test)]
    pub(super) fn stats(&self) -> (usize, usize, usize, usize) {
        (
            self.layers.len(),
            self.veils.len(),
            self.spare_pixels.len(),
            self.veil_worker.spawn_count,
        )
    }
}
