//! Compares the names of styles with those that the original models find.

use super::*;
use crate::{
    phone::{tables::Reading, test_models},
    words::Words,
};
use serde::Deserialize;

#[derive(Deserialize)]
struct Named {
    text: String,
    style: Style,
}

#[test]
#[ignore = "needs the models of the phone"]
fn styles_get_the_names_that_the_original_gives_them() {
    let folder = test_models();
    let words = Words::load(&folder.join("vocabulary.json")).unwrap();
    let models = Tables::open(&folder.join("words.safetensors"), Reading::Now).unwrap();
    let mut meaning = Meaning::load(&models, Team::new(1, |_| ()).unwrap()).unwrap();
    let wanted = std::fs::read(folder.join("reference-styles.json")).unwrap();
    let wanted: Vec<Named> = serde_json::from_slice(&wanted).unwrap();
    let mut same = 0;
    for Named { text, style } in &wanted {
        let started = std::time::Instant::now();
        let read = meaning.read(&words.prompt(text)).unwrap();
        let mapped = started.elapsed();
        let mut sound = meaning.map(&read);
        let length = sound.iter().map(|value| value * value).sum::<f32>().sqrt();
        sound.iter_mut().for_each(|value| *value /= length);
        let own = meaning.name(&sound);
        let all = started.elapsed();
        println!("{mapped:.0?} + {:.0?}  {text}", all - mapped);
        if own == *style {
            same += 1;
        } else {
            println!("  {own:?}\n  {style:?}");
        }
    }
    println!("{same} of {} styles have the same 12 names", wanted.len());
    assert!(same + 2 >= wanted.len());
}
