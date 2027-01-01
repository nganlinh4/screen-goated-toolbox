use super::*;

fn order(json: Value) -> Order {
    serde_json::from_value(json).unwrap()
}

#[test]
fn every_order_of_the_page_is_understood() {
    let prompts = json!([{ "text": "Lush Strings", "weight": 0.5 }]);
    assert!(matches!(
        order(json!({ "do": "get" })),
        Order::Page(PageOrder::Get)
    ));
    assert!(matches!(
        order(json!({ "do": "hurry" })),
        Order::Page(PageOrder::Hurry)
    ));
    for worker_order in [
        json!({ "do": "play", "take": 1, "prompts": prompts, "blocks": 5, "drums": true }),
        json!({ "do": "steer", "take": 1, "prompts": prompts, "drums": false }),
        json!({ "do": "more", "take": 1, "blocks": 2 }),
        json!({ "do": "stop" }),
    ] {
        assert!(matches!(order(worker_order), Order::Worker(_)));
    }
    for other in ["drag_window", "{}", r#"{"do":"format"}"#] {
        assert!(serde_json::from_str::<Order>(other).is_err(), "{other}");
    }
}

/// Runs the installed engine without a window, as the page would use it.
#[test]
#[ignore = "downloads the music engine and plays for a few seconds"]
fn the_engine_plays_what_the_page_orders() {
    let music = Music::open(SendHwnd::default(), 0).unwrap();
    assert!(music.obey(r#"{"do":"get"}"#));
    let wait = |found: &dyn Fn(&Value) -> bool| {
        let limit = Instant::now() + Duration::from_secs(600);
        loop {
            let news = music.news();
            for item in &news {
                assert_ne!(item["state"], "failed");
            }
            if let Some(item) = news.into_iter().find(|item| found(item)) {
                return item;
            }
            assert!(Instant::now() < limit);
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    let ready = wait(&|item| item["state"] == "ready");
    println!("one block takes {} ms", ready["blockMs"]);
    let prompts = json!([{ "text": "Funk", "weight": 1.0 }]);
    for take in 1..=3 {
        let started = Instant::now();
        let play =
            json!({ "do": "play", "take": take, "prompts": prompts, "blocks": 3, "drums": true });
        assert!(music.obey(&play.to_string()));
        let first = wait(&|item| item["type"] == "dj-music" && item["take"] == take);
        println!("take {take} sounds after {:?}", started.elapsed());
        let sound = base64::engine::general_purpose::STANDARD
            .decode(first["sound"].as_str().unwrap())
            .unwrap();
        assert_eq!(sound.len(), protocol::BLOCK_BYTES);
    }
}
