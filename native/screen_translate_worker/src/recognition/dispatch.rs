//! Decides which reader each line goes to and hands out full batches meanwhile.
//!
//! The classifiers take a while on the processor, and the graphics card would wait for
//! them. Readers take their lines widest first, so lines are classified in that order
//! too: a batch that fills up is the one the reader would have made from all its lines.

use super::{
    lines,
    router::{Route, Router},
};
use anyhow::Result;
use image::RgbImage;
use std::{
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc::{Sender, channel},
    },
    thread,
};

/// Every line's route, and the lines each reader still has to read, widest first.
pub(super) struct Dispatched {
    pub routes: Vec<Route>,
    pub waiting: Vec<Vec<usize>>,
}

/// Calls `read` with a reader and its lines for every batch that fills up before the
/// last line is classified. Later batches stay in `waiting`.
pub(super) fn dispatch(
    routers: &mut [Router],
    readers: usize,
    crops: &[RgbImage],
    cancel: &AtomicBool,
    mut read: impl FnMut(usize, &[usize]) -> Result<()>,
) -> Result<Dispatched> {
    let widths = crops.iter().map(lines::width).collect::<Vec<_>>();
    let order = lines::widest_first(&widths);
    let next = AtomicUsize::new(0);
    thread::scope(|scope| {
        let (routed, arriving) = channel();
        let jobs = routers
            .iter_mut()
            .map(|router| {
                let (routed, order, next) = (routed.clone(), &order, &next);
                scope.spawn(move || classify(router, crops, order, next, cancel, &routed))
            })
            .collect::<Vec<_>>();
        drop(routed);
        let mut arrivals = Arrivals::new(&order, &widths, readers);
        while !arrivals.complete() {
            arriving.try_iter().for_each(|route| arrivals.add(route));
            if arrivals.complete() {
                break;
            }
            if let Some((reader, batch)) = arrivals.full_batch() {
                read(reader, &batch)?;
            } else if let Ok(route) = arriving.recv() {
                arrivals.add(route);
            } else {
                break; // A classifier failed; joining it returns the reason.
            }
        }
        for job in jobs {
            job.join()
                .map_err(|_| anyhow::anyhow!("script classifier thread failed"))??;
        }
        arrivals.finish()
    })
}

/// Classifies lines until none are left or nobody waits for them any more.
fn classify(
    router: &mut Router,
    crops: &[RgbImage],
    order: &[usize],
    next: &AtomicUsize,
    cancel: &AtomicBool,
    routed: &Sender<(usize, Route)>,
) -> Result<()> {
    loop {
        super::pipeline::check(cancel)?;
        let place = next.fetch_add(1, Ordering::Relaxed);
        let Some(&line) = order.get(place) else {
            return Ok(());
        };
        if routed.send((place, router.select(&crops[line])?)).is_err() {
            return Ok(());
        }
    }
}

/// Routes as they arrive. Classifiers overtake each other, so a line only joins its
/// reader's queue once every wider line has a route.
struct Arrivals<'a> {
    order: &'a [usize],
    widths: &'a [usize],
    routes: Vec<Option<Route>>,
    placed: usize,
    waiting: Vec<Vec<usize>>,
}

impl<'a> Arrivals<'a> {
    fn new(order: &'a [usize], widths: &'a [usize], readers: usize) -> Self {
        Self {
            order,
            widths,
            routes: vec![None; order.len()],
            placed: 0,
            waiting: vec![Vec::new(); readers],
        }
    }

    fn add(&mut self, (place, route): (usize, Route)) {
        self.routes[self.order[place]] = Some(route);
        while let Some(&line) = self.order.get(self.placed)
            && let Some(route) = &self.routes[line]
        {
            self.waiting[route.readers[0]].push(line);
            self.placed += 1;
        }
    }

    fn complete(&self) -> bool {
        self.placed == self.order.len()
    }

    /// Takes a full batch from the reader with the most lines waiting.
    fn full_batch(&mut self) -> Option<(usize, Vec<usize>)> {
        let (reader, waiting) = self
            .waiting
            .iter_mut()
            .enumerate()
            .max_by_key(|(reader, waiting)| (waiting.len(), std::cmp::Reverse(*reader)))?;
        let size = lines::batch_size(self.widths[*waiting.first()?]);
        (waiting.len() >= size).then(|| (reader, waiting.drain(..size).collect()))
    }

    fn finish(self) -> Result<Dispatched> {
        let routes = self.routes.into_iter().collect::<Option<Vec<_>>>();
        Ok(Dispatched {
            routes: routes.ok_or_else(|| anyhow::anyhow!("a line was not classified"))?,
            waiting: self.waiting,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn route(reader: usize) -> Route {
        Route {
            readers: [reader, 0],
            alternative_observed: false,
            hinted: None,
            traces: Vec::new(),
        }
    }

    /// The batches a reader makes from the given lines.
    fn batches(own: &[usize], widths: &[usize]) -> Vec<Vec<usize>> {
        let own_widths = own.iter().map(|&line| widths[line]).collect::<Vec<_>>();
        let batches = lines::Sizes::Batched.batches(&own_widths).into_iter();
        batches
            .map(|batch| batch.into_iter().map(|index| own[index]).collect())
            .collect()
    }

    #[test]
    fn early_batches_are_the_ones_made_from_all_lines() {
        let widths = (0..90).map(|i| 60 + (i * 7919) % 2900).collect::<Vec<_>>();
        let order = lines::widest_first(&widths);
        let reader_of = |line: usize| usize::from(line % 5 == 0);
        let mut arrivals = Arrivals::new(&order, &widths, 2);
        let mut read = vec![Vec::new(); 2];
        // Classifiers overtake each other: every pair arrives the wrong way round.
        for pair in (0..order.len()).collect::<Vec<_>>().chunks(2) {
            for &place in pair.iter().rev() {
                arrivals.add((place, route(reader_of(order[place]))));
            }
            while let Some((reader, batch)) = arrivals.full_batch() {
                read[reader].push(batch);
            }
        }
        assert!(arrivals.complete());
        assert!(!read[0].is_empty() && !read[1].is_empty());
        let dispatched = arrivals.finish().unwrap();
        for (reader, mut early) in read.into_iter().enumerate() {
            early.extend(batches(&dispatched.waiting[reader], &widths));
            let own = (0..widths.len())
                .filter(|&line| reader_of(line) == reader)
                .collect::<Vec<_>>();
            assert_eq!(early, batches(&own, &widths));
        }
    }

    #[test]
    fn a_line_waits_for_every_wider_one() {
        let widths = [3200, 3100, 3000, 2900];
        let order = lines::widest_first(&widths);
        let mut arrivals = Arrivals::new(&order, &widths, 1);
        for place in [3, 2, 1] {
            arrivals.add((place, route(0)));
            assert!(arrivals.full_batch().is_none());
        }
        arrivals.add((0, route(0)));
        assert_eq!(arrivals.full_batch(), Some((0, vec![0, 1, 2])));
        assert!(arrivals.full_batch().is_none());
    }
}
