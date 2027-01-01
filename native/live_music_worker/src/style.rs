//! Turns the listener's prompts into the style the composer follows.
//!
//! This happens beside the music. Somebody who drags changes the mix many times a second,
//! and new words take a while to read, but the music must not wait for either.

use crate::{
    composer::{Style, TOKENS},
    engine::{Duty, Engine, Model, Port},
    words::Words,
};
use anyhow::{Context, Result, bail};
use sgt_live_music_protocol::Prompt;
use std::{
    collections::HashMap,
    path::Path,
    sync::mpsc::{self, Receiver, Sender, TryRecvError},
};

/// The longest prompt the model reads, in word pieces.
const LENGTH: usize = 128;
const MEANING: usize = 768;
const START: i32 = 1;
/// Turning a knob uses the same texts again and again.
const REMEMBERED: usize = 256;

/// What the listener wants to hear.
struct Wish {
    number: u64,
    prompts: Vec<Prompt>,
    drums: bool,
}

/// A wish in the composer's own terms.
pub(crate) struct Answer {
    number: u64,
    pub style: Style,
    pub drums: bool,
}

pub(crate) struct Stylist {
    wishes: Sender<Wish>,
    answers: Receiver<Result<Answer>>,
    asked: u64,
}

impl Stylist {
    pub(crate) fn hire(mut reader: Reader) -> Result<Self> {
        let (wishes, todo) = mpsc::channel();
        let (done, answers) = mpsc::channel();
        std::thread::Builder::new()
            .name("style".into())
            .spawn(move || serve(&todo, &done, |prompts| reader.blend(prompts)))?;
        Ok(Self {
            wishes,
            answers,
            asked: 0,
        })
    }

    pub(crate) fn ask(&mut self, prompts: Vec<Prompt>, drums: bool) -> Result<()> {
        self.asked += 1;
        let wish = Wish {
            number: self.asked,
            prompts,
            drums,
        };
        if self.wishes.send(wish).is_err() {
            bail!("the stylist stopped");
        }
        Ok(())
    }

    /// Waits for the answer to the last wish.
    pub(crate) fn wait(&self) -> Result<Answer> {
        loop {
            let answer = self.answers.recv().context("the stylist stopped")??;
            if answer.number == self.asked {
                return Ok(answer);
            }
        }
    }

    /// The newest answer, if there is one since the last call.
    pub(crate) fn news(&self) -> Result<Option<Answer>> {
        let mut newest = None;
        loop {
            match self.answers.try_recv() {
                Ok(answer) => newest = Some(answer?),
                Err(TryRecvError::Empty) => return Ok(newest),
                Err(TryRecvError::Disconnected) => bail!("the stylist stopped"),
            }
        }
    }
}

/// Answers wishes until nobody has any. Only the newest one counts.
fn serve(
    todo: &Receiver<Wish>,
    done: &Sender<Result<Answer>>,
    mut blend: impl FnMut(&[Prompt]) -> Result<Style>,
) {
    while let Ok(wish) = todo.recv() {
        let wish = todo.try_iter().last().unwrap_or(wish);
        let answer = blend(&wish.prompts).map(|style| Answer {
            number: wish.number,
            style,
            drums: wish.drums,
        });
        let failed = answer.is_err();
        if done.send(answer).is_err() || failed {
            return;
        }
    }
}

/// Knows what words mean to the music model.
pub(crate) struct Reader {
    words: Words,
    reader: Model,
    mapper: Model,
    namer: Model,
    meanings: HashMap<String, Vec<f32>>,
}

impl Reader {
    pub(crate) fn load(engine: &Engine, models: &Path) -> Result<Self> {
        let open = |name: &str, inputs| engine.open(&models.join(name), inputs, Duty::Sometimes);
        Ok(Self {
            words: Words::load(&models.join("vocabulary.json"))?,
            reader: open(
                "text.onnx",
                vec![
                    Port::small("ids", &[1, LENGTH]),
                    Port::real("paddings", &[1, LENGTH]),
                ],
            )?,
            mapper: open("mapper.onnx", vec![Port::real("embedding", &[1, MEANING])])?,
            namer: open("quantizer.onnx", vec![Port::real("style", &[1, MEANING])])?,
            meanings: HashMap::new(),
        })
    }

    /// The style in the middle of all prompts, closer to the ones with more weight.
    fn blend(&mut self, prompts: &[Prompt]) -> Result<Style> {
        let total: f32 = prompts.iter().map(|prompt| prompt.weight).sum();
        let mut blend = vec![0.0; MEANING];
        for prompt in prompts {
            let share = prompt.weight / total;
            for (sum, value) in blend.iter_mut().zip(self.meaning(&prompt.text)?) {
                *sum += share * value;
            }
        }
        self.mapper.input("embedding")?.copy_from_slice(&blend);
        self.mapper.run()?;
        let style = self.mapper.output::<f32, _>("style", <[f32]>::to_vec)?;
        let length = style.iter().map(|value| value * value).sum::<f32>().sqrt();
        for (target, value) in self.namer.input("style")?.iter_mut().zip(style) {
            *target = value / length;
        }
        self.namer.run()?;
        let tokens = self
            .namer
            .output::<i32, _>("tokens", |tokens| <[i32; TOKENS]>::try_from(tokens))?
            .context("the music model named the style in another way")?;
        Ok(tokens.map(i64::from))
    }

    fn meaning(&mut self, text: &str) -> Result<&[f32]> {
        if !self.meanings.contains_key(text) {
            if self.meanings.len() >= REMEMBERED {
                self.meanings.clear();
            }
            let meaning = self.read(text)?;
            self.meanings.insert(text.to_owned(), meaning);
        }
        Ok(&self.meanings[text])
    }

    fn read(&mut self, text: &str) -> Result<Vec<f32>> {
        let mut pieces = self.words.split(text);
        pieces.insert(0, START);
        pieces.truncate(LENGTH);
        let ids = self.reader.input::<i32>("ids")?;
        ids.fill(0);
        ids[..pieces.len()].copy_from_slice(&pieces);
        let empty = self.reader.input::<f32>("paddings")?;
        empty.fill(1.0);
        empty[..pieces.len()].fill(0.0);
        self.reader.run()?;
        self.reader.output::<f32, _>("embedding", <[f32]>::to_vec)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stylist(blend: fn(&[Prompt]) -> Result<Style>) -> (Stylist, impl FnOnce()) {
        let (wishes, todo) = mpsc::channel();
        let (done, answers) = mpsc::channel();
        let stylist = Stylist {
            wishes,
            answers,
            asked: 0,
        };
        let work = move || {
            std::thread::spawn(move || serve(&todo, &done, blend));
        };
        (stylist, work)
    }

    fn mix(weight: f32) -> Vec<Prompt> {
        vec![Prompt {
            text: "Lo-fi".into(),
            weight,
        }]
    }

    #[test]
    fn a_drag_costs_one_answer_to_its_newest_wish() {
        let (mut stylist, work) = stylist(|prompts| Ok([prompts[0].weight as i64; TOKENS]));
        for weight in 1..=9 {
            stylist.ask(mix(weight as f32), weight == 9).unwrap();
        }
        assert!(stylist.news().unwrap().is_none());
        work();
        let answer = stylist.answers.recv().unwrap().unwrap();
        assert_eq!((answer.number, answer.style[0], answer.drums), (9, 9, true));
        assert!(stylist.news().unwrap().is_none());
    }

    #[test]
    fn new_music_waits_for_its_own_style() {
        let (mut stylist, work) = stylist(|prompts| Ok([prompts[0].weight as i64; TOKENS]));
        work();
        for weight in 1..=5 {
            stylist.ask(mix(weight as f32), true).unwrap();
            assert_eq!(stylist.wait().unwrap().style[0], weight);
        }
        stylist.ask(mix(6.0), true).unwrap();
        stylist.ask(mix(7.0), true).unwrap();
        assert_eq!(stylist.wait().unwrap().style[0], 7);
    }

    #[test]
    fn a_failure_reaches_the_band() {
        let (mut stylist, work) = stylist(|_| bail!("no such word"));
        work();
        stylist.ask(mix(1.0), true).unwrap();
        assert!(stylist.wait().is_err());
        assert!(stylist.news().is_err());
    }
}
