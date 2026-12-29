//! Frame-time telemetry collected across a splash run and logged on exit.

use std::time::Instant;

pub(super) struct PerfLog {
    frames: u32,
    sum_cpu_ms: f32,
    max_cpu_ms: f32,
    max_draw_ms: f32,
    max_compose_ms: f32,
    max_present_ms: f32,
    max_dt_ms: f32,
    prev_start: Option<Instant>,
    dts_ms: [f32; 512],
    dt_count: usize,
    await_at: Option<Instant>,
    await_ms: f32,
}

impl PerfLog {
    pub(super) fn new() -> Self {
        Self {
            frames: 0,
            sum_cpu_ms: 0.0,
            max_cpu_ms: 0.0,
            max_draw_ms: 0.0,
            max_compose_ms: 0.0,
            max_present_ms: 0.0,
            max_dt_ms: 0.0,
            prev_start: None,
            dts_ms: [0.0; 512],
            dt_count: 0,
            await_at: None,
            await_ms: 0.0,
        }
    }

    pub(super) fn note_await(&mut self, at: Instant) {
        self.await_at.get_or_insert(at);
    }

    pub(super) fn note_part(&mut self, at: Instant) {
        if let Some(since) = self.await_at.take() {
            self.await_ms = at.duration_since(since).as_secs_f32() * 1000.0;
        }
    }

    pub(super) fn record(
        &mut self,
        start: Instant,
        draw_ms: f32,
        compose_ms: f32,
        present_ms: f32,
    ) {
        let cpu_ms = draw_ms + compose_ms + present_ms;
        self.frames = self.frames.saturating_add(1);
        self.sum_cpu_ms += cpu_ms;
        self.max_cpu_ms = self.max_cpu_ms.max(cpu_ms);
        self.max_draw_ms = self.max_draw_ms.max(draw_ms);
        self.max_compose_ms = self.max_compose_ms.max(compose_ms);
        self.max_present_ms = self.max_present_ms.max(present_ms);
        if let Some(prev) = self.prev_start.replace(start) {
            let dt_ms = start.duration_since(prev).as_secs_f32() * 1000.0;
            self.max_dt_ms = self.max_dt_ms.max(dt_ms);
            self.dts_ms[self.dt_count & 511] = dt_ms;
            self.dt_count = self.dt_count.saturating_add(1);
        }
    }

    pub(super) fn log(mut self) {
        let n = self.dt_count.min(self.dts_ms.len());
        let p95_dt = if n > 0 {
            let slice = &mut self.dts_ms[..n];
            slice.sort_by(f32::total_cmp);
            slice[(n * 95 / 100).min(n - 1)]
        } else {
            0.0
        };
        let avg_cpu = if self.frames > 0 {
            self.sum_cpu_ms / self.frames as f32
        } else {
            0.0
        };
        crate::log_info!(
            "[Splash] perf: frames={} avg_cpu={avg_cpu:.2}ms max_cpu={:.2}ms p95_dt={p95_dt:.2}ms max_dt={:.2}ms max_draw={:.2}ms max_compose={:.2}ms max_present={:.2}ms await={:.2}ms",
            self.frames,
            self.max_cpu_ms,
            self.max_dt_ms,
            self.max_draw_ms,
            self.max_compose_ms,
            self.max_present_ms,
            self.await_ms,
        );
    }
}
