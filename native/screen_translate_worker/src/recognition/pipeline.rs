use super::{
    budget::Budget,
    choice::{Candidate, choose},
    dispatch::{Dispatched, dispatch},
    lines,
    plan::Plan,
    reader::{Answer, Work, unread},
    router::Router,
    slot::Slot,
};
use anyhow::{Context, Result, bail};
use image::RgbImage;
use sgt_screen_text_detector_protocol::{
    recognition::{Completion, Reading},
    stream::Region,
};
use std::{
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::Instant,
};

pub(super) struct Capture<'a> {
    pub capture_id: u64,
    pub image: &'a RgbImage,
    pub regions: &'a [Region],
    pub cancel: &'a AtomicBool,
    pub load_ahead: bool,
}

/// The prepared lines of one capture, handed to one reader after another.
struct Lines<'a> {
    capture_id: u64,
    crops: &'a [RgbImage],
    regions: &'a [Region],
    cancel: &'a AtomicBool,
}

/// A line that more readers will look at, with the best answer so far.
struct Pending {
    reader: usize,
    answer: Answer,
    readers_left: usize,
}

impl Lines<'_> {
    fn work(&self, indices: &[usize]) -> u64 {
        indices.iter().map(|&i| lines::work(&self.crops[i])).sum()
    }

    /// Settles every given line, as unread once `until` has passed. A reader that would
    /// start too late is not even loaded.
    fn read(
        &self,
        slot: &mut Slot,
        indices: &[usize],
        attempt: u8,
        until: Instant,
        mut emit: impl FnMut(Answer) -> Result<()>,
    ) -> Result<()> {
        let started = Instant::now();
        if started >= until {
            for &i in indices {
                emit(unread(self.capture_id, &self.regions[i]))?;
            }
        } else {
            let crops = indices.iter().map(|&i| &self.crops[i]).collect::<Vec<_>>();
            let regions = indices
                .iter()
                .map(|&i| self.regions[i].clone())
                .collect::<Vec<_>>();
            let work = Work {
                capture_id: self.capture_id,
                crops: &crops,
                regions: &regions,
                cancel: self.cancel,
                until,
            };
            slot.reader()?.recognize(&work, emit)?;
        }
        eprintln!(
            "[DetectorPerf] capture={} reader={} attempt={attempt} regions={} reader_ms={:.1} stopped={}",
            self.capture_id,
            slot.name(),
            indices.len(),
            started.elapsed().as_secs_f64() * 1000.0,
            Instant::now() >= until
        );
        Ok(())
    }
}

pub(super) fn recognize(
    routers: &mut [Router],
    readers: &mut [Slot],
    capture: Capture<'_>,
    emit: &mut impl FnMut(&Completion) -> Result<()>,
) -> Result<()> {
    let Capture {
        capture_id,
        image,
        regions,
        cancel,
        load_ahead,
    } = capture;
    let started = Instant::now();
    let budget = Budget::starting(started);
    let mut pixels = 0_u64;
    let mut crops = Vec::with_capacity(regions.len());
    for region in regions {
        check(cancel)?;
        let crop = crate::localization::crop(image, region, regions)?;
        pixels += u64::from(crop.width()) * u64::from(crop.height());
        if pixels > 80_000_000 {
            bail!("reader crop set exceeds memory budget");
        }
        crops.push(crop);
    }
    let lines = Lines {
        capture_id,
        crops: &crops,
        regions,
        cancel,
    };
    // What to do with a reading depends on the routes of its neighbors, so early ones wait.
    let mut early = Vec::new();
    let Dispatched { routes, waiting } =
        dispatch(routers, readers.len(), &crops, cancel, |reader, batch| {
            lines.read(&mut readers[reader], batch, 0, budget.end(), |answer| {
                early.push(answer);
                Ok(())
            })
        })?;
    eprintln!(
        "[DetectorPerf] capture={capture_id} routing_ms={:.1} regions={} early={}",
        started.elapsed().as_secs_f64() * 1000.0,
        regions.len(),
        early.len()
    );
    let hinted = readers.iter().map(Slot::is_hinted).collect::<Vec<_>>();
    let plan = Plan::new(routes, &hinted, regions);
    let ids = regions
        .iter()
        .enumerate()
        .map(|(i, r)| (r.id, i))
        .collect::<std::collections::HashMap<_, _>>();
    let mut retry_groups = vec![Vec::new(); readers.len()];
    let mut pending = regions.iter().map(|_| None).collect::<Vec<_>>();
    let mut settle = |answer: Answer| {
        let region_id = answer.completion.region_id;
        let i = ids[&region_id];
        let reader = plan.first(i);
        let unreadable = matches!(answer.completion.reading, Reading::Unresolved(_));
        let next = plan.next(i, &answer);
        if !next.is_empty() || unreadable {
            eprintln!(
                "[DetectorPerf] capture={capture_id} region={region_id} primary={reader} next={next:?} unreadable={unreadable}"
            );
        }
        if next.is_empty() {
            return emit(&answer.completion);
        }
        next.iter().for_each(|&reader| retry_groups[reader].push(i));
        pending[i] = Some(Pending {
            reader,
            answer,
            readers_left: next.len(),
        });
        Ok(())
    };
    for answer in early {
        settle(answer)?;
    }
    let mut primary_groups = readers
        .iter_mut()
        .zip(waiting)
        .filter(|(_, indices)| !indices.is_empty())
        .collect::<Vec<_>>();
    // Catalog order is not capture priority. Schedule the largest normalized
    // text workload first; all readers retain the same regions and batches.
    primary_groups.sort_by_cached_key(|(_, indices)| {
        std::cmp::Reverse(
            indices
                .iter()
                .map(|&i| lines::width(&crops[i]))
                .sum::<usize>(),
        )
    });
    let work = primary_groups.iter().map(|(_, group)| lines.work(group));
    let mut shares = budget.split(work.collect());
    let first = primary_groups.len().min(1);
    let (largest, others) = primary_groups.split_at_mut(first);
    thread::scope(|scope| {
        let loading = load_ahead.then(|| {
            let mut slots = others.iter_mut().map(|(slot, _)| slot);
            scope.spawn(move || slots.try_for_each(|slot| slot.reader().map(drop)))
        });
        for (slot, indices) in largest {
            lines.read(slot, indices, 0, shares.next(Instant::now()), &mut settle)?;
        }
        loading.map_or(Ok(()), |job| {
            job.join()
                .map_err(|_| anyhow::anyhow!("reader loading thread failed"))?
        })
    })?;
    for (slot, indices) in others {
        lines.read(slot, indices, 0, shares.next(Instant::now()), &mut settle)?;
    }
    // Which readings came early varies, but equally wide lines must share the same batches.
    retry_groups
        .iter_mut()
        .for_each(|lines| lines.sort_unstable());
    // Alphabets decide between readings while another slot is borrowed.
    let alphabets = readers.iter().map(Slot::alphabet).collect::<Vec<_>>();
    let retry_groups = readers
        .iter_mut()
        .zip(retry_groups)
        .enumerate()
        .filter(|(_, (_, indices))| !indices.is_empty())
        .collect::<Vec<_>>();
    let work = retry_groups.iter().map(|(_, (_, group))| lines.work(group));
    let mut shares = budget.split(work.collect());
    let candidate = |reader: usize, answer| Candidate {
        reader,
        alphabet: &alphabets[reader],
        hinted: hinted[reader],
        answer,
    };
    for (reader, (slot, indices)) in retry_groups {
        let until = shares.next(Instant::now());
        lines.read(slot, &indices, 1, until, |answer| {
            let line = &mut pending[ids[&answer.completion.region_id]];
            let before = line.take().context("missing primary reading")?;
            let best = choose(
                candidate(before.reader, before.answer),
                candidate(reader, answer),
                &alphabets[0],
            );
            if before.readers_left == 1 {
                return emit(&best.answer.completion);
            }
            *line = Some(Pending {
                reader: best.reader,
                answer: best.answer,
                readers_left: before.readers_left - 1,
            });
            Ok(())
        })?;
    }
    Ok(())
}

pub(super) fn check(cancel: &AtomicBool) -> Result<()> {
    if cancel.load(Ordering::Acquire) {
        bail!("capture cancelled");
    }
    Ok(())
}
