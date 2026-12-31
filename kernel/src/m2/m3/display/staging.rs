// Private single-owner dirty-grid staging. All calls run under KERNEL, IF=0.
use super::{paging, wire, FRAME_COUNT};
use kernel_core::{Frames, Owner};

const MAX_PAGES: usize = 2025;
const WORDS: usize = 128;
const TILE_BYTES: usize = 1024;

pub(super) struct Batch {
    geometry: Option<wire::Geometry>,
    token: u64,
    next_token: u64,
    page_limit: usize,
    held: usize,
    pages: [u64; MAX_PAGES],
    staged: [u64; WORDS],
    seen: [u64; FRAME_COUNT.div_ceil(64)],
    quarantined: bool,
}
impl Batch {
    pub(super) const fn new() -> Self {
        Self {
            geometry: None,
            token: 0,
            next_token: 1,
            page_limit: 0,
            held: 0,
            pages: [0; MAX_PAGES],
            staged: [0; WORDS],
            seen: [0; FRAME_COUNT.div_ceil(64)],
            quarantined: false,
        }
    }
    pub(super) fn active(&self) -> bool {
        self.token != 0 && !self.quarantined
    }

    pub(super) fn abort(&mut self, frames: &mut Frames<FRAME_COUNT>) -> Result<(), i64> {
        // Invalidate before any fallible cleanup; never allocate to discard.
        self.token = 0;
        self.geometry = None;
        self.staged.fill(0);
        for page in &mut self.pages {
            if *page == 0 {
                continue;
            }
            if frames
                .free(*page, Owner::Kernel, paging::zero_dynamic)
                .is_ok()
            {
                *page = 0;
            } else {
                self.quarantined = true;
            }
        }
        self.held = self.pages.iter().filter(|p| **p != 0).count();
        if self.quarantined {
            return Err(-14);
        }
        self.page_limit = 0;
        Ok(())
    }
    pub(super) fn begin(
        &mut self,
        frames: &mut Frames<FRAME_COUNT>,
        g: wire::Geometry,
    ) -> Result<u64, i64> {
        self.abort(frames)?;
        g.validate().map_err(|_| -1)?;
        let count = g.width.div_ceil(32) as usize * g.height.div_ceil(8) as usize;
        let limit = count.div_ceil(4);
        if limit == 0 || limit > MAX_PAGES {
            return Err(-1);
        }
        let next = self.next_token.checked_add(1).ok_or(-7)?;
        self.token = self.next_token;
        self.next_token = next;
        self.page_limit = limit;
        self.geometry = Some(g);
        Ok(self.token)
    }
    fn fail<T>(&mut self, frames: &mut Frames<FRAME_COUNT>, error: i64) -> Result<T, i64> {
        self.abort(frames)?;
        Err(error)
    }
    fn owned(frames: &Frames<FRAME_COUNT>, page: u64) -> bool {
        page != 0
            && frames.owner(page) == Ok(Owner::Kernel)
            && frames
                .alias(page)
                .is_ok_and(|a| a.total == 0 && a.writable == 0 && a.executable == 0)
    }
    fn shape(&self) -> Result<wire::Geometry, i64> {
        if !self.active() {
            return Err(-5);
        }
        let g = self.geometry.ok_or(-14)?;
        g.validate().map_err(|_| -14)?;
        let tiles = g.width.div_ceil(32) as usize * g.height.div_ceil(8) as usize;
        if self.page_limit != tiles.div_ceil(4)
            || self.page_limit > MAX_PAGES
            || self.held > self.page_limit
        {
            return Err(-14);
        }
        Ok(g)
    }
    fn ledger(&self, frames: &Frames<FRAME_COUNT>) -> Result<wire::Geometry, i64> {
        let g = self.shape()?;
        let mut count = 0;
        for (i, page) in self.pages.iter().copied().enumerate() {
            if page == 0 {
                continue;
            }
            if i >= self.page_limit || !Self::owned(frames, page) {
                return Err(-14);
            }
            count += 1;
        }
        if count != self.held {
            return Err(-14);
        }
        Ok(g)
    }
    pub(super) fn stage(
        &mut self,
        frames: &mut Frames<FRAME_COUNT>,
        tile: wire::FrameTile,
        payload: &[u8],
    ) -> Result<u64, i64> {
        let result = self.stage_inner(frames, tile, payload);
        match result {
            Ok(n) => Ok(n),
            Err(e) => self.fail(frames, e),
        }
    }
    fn stage_inner(
        &mut self,
        frames: &mut Frames<FRAME_COUNT>,
        tile: wire::FrameTile,
        payload: &[u8],
    ) -> Result<u64, i64> {
        // Only the destination is accessed here; present revalidates the entire batch.
        let g = self.shape()?;
        if tile.epoch != g.epoch || tile.token != self.token {
            return Err(-5);
        }
        tile.validate(g, payload.len()).map_err(|_| -1)?;
        wire::validate_pixels(payload).map_err(|_| -1)?;
        let r = tile.rectangle;
        let at = (r.y / 8 * g.width.div_ceil(32) + r.x / 32) as usize;
        let group = at / 4;
        if group >= self.page_limit {
            return Err(-1);
        }
        if self.pages[group] == 0 {
            if self.held >= self.page_limit {
                return Err(-7);
            }
            let page = frames
                .allocate(Owner::Kernel, paging::zero_dynamic)
                .map_err(|_| -7)?;
            self.pages[group] = page;
            self.held += 1;
        }
        let page = self.pages[group];
        if !Self::owned(frames, page) {
            return Err(-14);
        }
        paging::physical(page, |p| {
            // SAFETY: Ledger exclusively owns the unaliased normal page. The
            // validated whole tile fits its fixed 1024-byte slot; scratch ends here.
            unsafe {
                core::ptr::copy_nonoverlapping(
                    payload.as_ptr(),
                    p.add(at % 4 * TILE_BYTES),
                    payload.len(),
                );
            }
        });
        self.staged[at / 64] |= 1 << (at % 64);
        Ok((payload.len() / 4) as u64)
    }
    fn rectangle(g: wire::Geometry, at: usize) -> wire::Rectangle {
        let columns = g.width.div_ceil(32) as usize;
        let x = (at % columns) as u32 * 32;
        let y = (at / columns) as u32 * 8;
        wire::Rectangle {
            x,
            y,
            width: (g.width - x).min(32) as u16,
            height: (g.height - y).min(8) as u16,
        }
    }
    fn tile_bytes(&self, at: usize, bytes: &mut [u8; TILE_BYTES]) {
        paging::physical(self.pages[at / 4], |p| {
            // SAFETY: Preflight proved this private page and complete slot;
            // destination is a distinct stack buffer and no pointer escapes.
            unsafe {
                core::ptr::copy_nonoverlapping(
                    p.add(at % 4 * TILE_BYTES),
                    bytes.as_mut_ptr(),
                    TILE_BYTES,
                );
            }
        });
    }
    fn rows(r: wire::Rectangle, bytes: &[u8; TILE_BYTES], write: bool) -> Result<(), i64> {
        let width = usize::from(r.width);
        let mut row = [0u32; 32];
        for y in 0..usize::from(r.height) {
            for (x, pixel) in row.iter_mut().enumerate().take(width) {
                let offset = (y * width + x) * 4;
                *pixel = u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap());
            }
            if write {
                crate::framebuffer::write_pixels(r.x, r.y + y as u32, &row[..width])
                    .map_err(|_| -14)?;
            } else {
                crate::framebuffer::validate_pixels(r.x, r.y + y as u32, &row[..width])
                    .map_err(|_| -14)?;
            }
        }
        Ok(())
    }
    pub(super) fn present(
        &mut self,
        frames: &mut Frames<FRAME_COUNT>,
        token: u64,
    ) -> Result<(u64, u64), i64> {
        if !self.active() || token != self.token {
            return self.fail(frames, -5);
        }
        let result = self.present_inner(frames);
        match result {
            Ok(counts) => {
                self.abort(frames)?;
                Ok(counts)
            }
            Err(e) => self.fail(frames, e),
        }
    }
    fn distinct_pages(&mut self) -> Result<(), i64> {
        // Static scratch avoids a page-sized kernel stack allocation and quadratic prefixes.
        self.seen.fill(0);
        for page in self.pages[..self.page_limit].iter().copied() {
            if page == 0 {
                continue;
            }
            let frame = page / 4096;
            if !page.is_multiple_of(4096) || frame >= FRAME_COUNT as u64 {
                return Err(-14);
            }
            let frame = frame as usize;
            let bit = 1u64 << (frame % 64);
            let word = &mut self.seen[frame / 64];
            if *word & bit != 0 {
                return Err(-14);
            }
            *word |= bit;
        }
        Ok(())
    }
    fn present_inner(&mut self, frames: &Frames<FRAME_COUNT>) -> Result<(u64, u64), i64> {
        let g = self.ledger(frames)?;
        let tiles = g.width.div_ceil(32) as usize * g.height.div_ceil(8) as usize;
        self.distinct_pages()?;
        let mut counts = (0, 0);
        let mut bytes = [0; TILE_BYTES];
        for at in 0..WORDS * 64 {
            if self.staged[at / 64] & (1 << (at % 64)) == 0 {
                continue;
            }
            if at >= tiles || self.pages[at / 4] == 0 {
                return Err(-14);
            }
            self.tile_bytes(at, &mut bytes);
            let r = Self::rectangle(g, at);
            Self::rows(r, &bytes, false)?;
            counts.0 += 1;
            counts.1 += u64::from(r.width) * u64::from(r.height);
        }
        if counts.0 == 0 {
            return Err(-1);
        }
        // All copies/output spans passed before stores. IF=0 ownership prevents
        // mutation between passes; this is not physical vblank/scanout atomicity.
        self.token = 0;
        for at in 0..tiles {
            if self.staged[at / 64] & (1 << (at % 64)) == 0 {
                continue;
            }
            self.tile_bytes(at, &mut bytes);
            Self::rows(Self::rectangle(g, at), &bytes, true)?;
        }
        Ok(counts)
    }
}
