//! Rasterize only the requested glyphs. Different pixel sizes can share a
//! texture, so zooming does not keep a full copy of every icon at each size.
use super::{ICON_ATLAS_GUTTER, ICON_SPRITE_COUNT, ICON_VECTORS, Icon, raster};
use eframe::egui::{
    self, Color32, ColorImage, Context, Rect, TextureHandle, TextureId, TextureOptions,
};

const PAGE_SIDE: usize = 128;
const RETIRE_AFTER_PASSES: u8 = 8;

type Tile = (TextureId, Rect);

#[derive(Default)]
struct Atlas {
    pages: Vec<Page>,
}

impl egui::cache::CacheTrait for Atlas {
    fn update(&mut self) {
        self.pages.retain_mut(|page| {
            // egui updates caches before draining this pass's texture deltas.
            if let Some(image) = page.initial.take() {
                page.handle.set(image, TextureOptions::LINEAR);
            }
            // Allow discarded layout passes and other viewports to share the page.
            page.idle += 1;
            page.idle < RETIRE_AFTER_PASSES
        });
    }

    fn len(&self) -> usize {
        self.pages.len()
    }
}

struct Scale {
    pixels: usize,
    icons: [Option<Rect>; ICON_SPRITE_COUNT],
}

struct Page {
    handle: TextureHandle,
    initial: Option<ColorImage>,
    side: usize,
    idle: u8,
    cursor: [usize; 2],
    row_height: usize,
    scales: Vec<Scale>,
}

impl Page {
    fn new(ctx: &Context, pixels: usize) -> Self {
        let side = PAGE_SIDE.max(pixels + 2 * ICON_ATLAS_GUTTER as usize);
        // Reserve the ID now. A single full upload includes every icon drawn on
        // this page during the first pass. Later additions update only one tile.
        let empty = ColorImage::filled([1; 2], Color32::TRANSPARENT);
        Self {
            handle: ctx.load_texture("icon-atlas", empty, TextureOptions::LINEAR),
            initial: Some(ColorImage::filled([side; 2], Color32::TRANSPARENT)),
            side,
            cursor: [0; 2],
            row_height: 0,
            idle: 0,
            scales: Vec::new(),
        }
    }

    fn add(&mut self, index: usize, pixels: usize) -> Option<Tile> {
        let gutter = ICON_ATLAS_GUTTER as usize;
        let cell = pixels + 2 * gutter;
        // Check the next row without consuming space if this page cannot fit it.
        let [mut x, mut y] = self.cursor;
        let mut row_height = self.row_height;
        if x + cell > self.side {
            x = 0;
            y += row_height;
            row_height = 0;
        }
        if cell > self.side || y + cell > self.side {
            return None;
        }
        self.row_height = row_height.max(cell);
        self.cursor = [x + cell, y];
        let (x, y) = (x + gutter, y + gutter);
        let mask = raster::rasterize_alpha(&ICON_VECTORS[index], pixels as u32);
        if let Some(image) = &mut self.initial {
            for (row, line) in mask.chunks_exact(pixels).enumerate() {
                let offset = (y + row) * self.side + x;
                for (dst, &alpha) in image.pixels_mut()[offset..][..pixels].iter_mut().zip(line) {
                    *dst = Color32::from_white_alpha(alpha);
                }
            }
        } else {
            let colors = mask.into_iter().map(Color32::from_white_alpha).collect();
            self.handle.set_partial(
                [x, y],
                ColorImage::new([pixels; 2], colors),
                TextureOptions::LINEAR,
            );
        }
        let uv = |x: usize, y: usize| {
            egui::pos2(x as f32 / self.side as f32, y as f32 / self.side as f32)
        };
        let region = Rect::from_min_max(uv(x, y), uv(x + pixels, y + pixels));
        if let Some(scale) = self.scales.iter_mut().find(|scale| scale.pixels == pixels) {
            scale.icons[index] = Some(region);
        } else {
            let mut icons = [None; ICON_SPRITE_COUNT];
            icons[index] = Some(region);
            self.scales.push(Scale { pixels, icons });
        }
        self.idle = 0;
        Some((self.handle.id(), region))
    }
}

impl Atlas {
    fn lookup(&mut self, index: usize, pixels: usize) -> Option<Tile> {
        for page in &mut self.pages {
            if let Some(scale) = page.scales.iter().find(|scale| scale.pixels == pixels)
                && let Some(uv) = scale.icons[index]
            {
                page.idle = 0;
                return Some((page.handle.id(), uv));
            }
        }
        self.pages
            .iter_mut()
            .find_map(|page| page.add(index, pixels))
    }
}

pub(super) fn icon_texture(ctx: &Context, icon: Icon, target: u32) -> Tile {
    let pixels = target.clamp(6, 512) as usize;
    let index = icon.sprite_index();
    if let Some(tile) = ctx.memory_mut(|m| m.caches.cache::<Atlas>().lookup(index, pixels)) {
        return tile;
    }
    let mut page = Page::new(ctx, pixels);
    let tile = page.add(index, pixels).unwrap();
    ctx.memory_mut(|m| m.caches.cache::<Atlas>().pages.push(page));
    tile
}
