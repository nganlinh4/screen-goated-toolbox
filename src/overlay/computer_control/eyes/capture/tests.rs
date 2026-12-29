use super::*;

const SCREEN: Screen = Screen {
    area: Area {
        left: -1920,
        top: 100,
        width: 1920,
        height: 1080,
    },
    number: 1,
    count: 2,
};

#[test]
fn what_is_painted_over_takes_the_colour_beside_it() {
    let mut pixels = [[1_u8; 4], [2; 4], [3; 4], [4; 4], [5; 4], [6; 4]].concat();
    paint_over(&mut pixels, 3, 1..3, 1..2);
    assert_eq!(pixels.as_chunks::<4>().0[3..], [[4; 4]; 3]);
    paint_over(&mut pixels, 3, 0..2, 0..1);
    assert_eq!(pixels.as_chunks::<4>().0[..3], [[3; 4]; 3]);
    paint_over(&mut pixels, 3, 2..2, 0..2);
}

#[test]
fn model_coordinates_round_trip_on_a_monitor_left_of_the_main_one() {
    assert_eq!(SCREEN.to_pixels(0.0, 0.0), (-1920, 100));
    assert_eq!(SCREEN.to_pixels(500.0, 500.0), (-960, 640));
    assert_eq!(SCREEN.to_model((-960, 640)), (500, 500));
}

#[test]
fn a_coordinate_never_leaves_its_monitor() {
    assert_eq!(SCREEN.to_pixels(1000.0, 1000.0), (-1, 1179));
    assert_eq!(SCREEN.to_pixels(-50.0, 4000.0), (-1920, 1179));
}

#[test]
fn pictures_shrink_to_the_short_edge_and_never_grow() {
    assert_eq!(picture_size(2560, 1080), (1820, 768));
    assert_eq!(picture_size(1080, 1920), (768, 1365));
    assert_eq!(picture_size(800, 600), (800, 600));
    assert_eq!(crop_output_size(360, 360), (720, 720));
    assert_eq!(crop_output_size(2560, 1080), (1820, 768));
}

#[test]
fn an_upright_monitor_gets_no_larger_picture_than_a_wide_one() {
    assert_eq!(grounder_size(2560, 1080, 1600), (1600, 674));
    assert_eq!(grounder_size(3840, 2160, 1600), (1600, 900));
    assert_eq!(grounder_size(1920, 1200, 1600), (1600, 1000));
    assert_eq!(grounder_size(1080, 1920, 1600), (900, 1600));
    assert_eq!(grounder_size(1440, 1440, 1600), (1264, 1264));
    assert_eq!(grounder_size(768, 540, 1280), (768, 540));
}

#[test]
fn a_piece_around_a_place_stays_on_its_monitor() {
    let piece = |place| {
        let area = SCREEN.piece_around(place, (768, 540));
        (area.left, area.top, area.width, area.height)
    };
    assert_eq!(piece((-960, 640)), (-1344, 370, 768, 540));
    assert_eq!(piece((-1, 1179)), (-768, 640, 768, 540));
    let all = SCREEN.piece_around((-960, 640), (4000, 4000));
    assert_eq!(all, SCREEN.area);
}

#[test]
fn a_close_up_stays_on_its_monitor() {
    let screen = in_use().unwrap();
    let corner = (screen.area.left, screen.area.top);
    let (area, jpeg) = close_up(screen, corner).unwrap();
    assert_eq!((area.left, area.top), corner);
    assert!(
        crate::image_decode::load_from_memory(&jpeg)
            .unwrap()
            .width() as i32
            == area.width * 2
    );
}

#[test]
fn a_line_of_text_is_noticed_and_a_cursor_is_not() {
    let look = |letters: usize| {
        let mut pixels = vec![20; 960 * 540 * 4];
        pixels[..letters * 4].fill(200);
        FineLook {
            screen: SCREEN,
            width: 960,
            pixels,
        }
    };
    assert!(!look(20).shows_more_than(&look(0)));
    assert!(look(300).shows_more_than(&look(0)));
}

#[test]
fn clipping_away_from_an_area_leaves_nothing() {
    let elsewhere = Area {
        left: 500,
        top: 500,
        width: 10,
        height: 10,
    };
    assert!(elsewhere.clipped_to(SCREEN.area).is_empty());
    assert_eq!(SCREEN.area.clipped_to(SCREEN.area), SCREEN.area);
}

#[test]
fn the_real_screen_becomes_a_jpeg_of_the_expected_size() {
    let screen = in_use().unwrap();
    let jpeg = picture(screen).unwrap();
    let decoded = crate::image_decode::load_from_memory(&jpeg).unwrap();
    let (width, height) = picture_size(screen.area.width, screen.area.height);
    assert_eq!(
        (decoded.width() as i32, decoded.height() as i32),
        (width, height)
    );
    assert_eq!(glance(screen).unwrap().len(), 128 * 72);
}
