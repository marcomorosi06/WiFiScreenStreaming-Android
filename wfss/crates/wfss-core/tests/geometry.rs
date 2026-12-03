// Test vectors of the geometry of the commands (section 33.3 of the
// specification): corners, borders between
// monitors, empty zones, two different scales.
//
// SPDX-License-Identifier: MIT (the WFSS project license, file LICENSE).

#![allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    missing_docs,
    reason = "test code"
)]

use wfss_core::geometry::{Layout, Monitor, Point};

fn m(stream: u32, x: i32, y: i32, w: u32, h: u32) -> Monitor {
    Monitor { stream, x, y, w, h }
}

fn p(stream: u32, x: u32, y: u32) -> Point {
    Point { stream, x, y }
}

#[test]
fn one_monitor_corners_and_rounding() {
    let l = Layout::new(&[m(7, 0, 0, 1920, 1080)]).unwrap();
    assert_eq!(l.size(), (1920, 1080));
    assert_eq!(l.pixel(0, 0), (0, 0));
    assert_eq!(l.pixel(65535, 65535), (1919, 1079));
    assert_eq!(l.locate(0, 0), Some(p(7, 0, 0)));
    assert_eq!(l.locate(1919, 1079), Some(p(7, 1919, 1079)));
    // The middle: 32767 * 1919 / 65535 = 959.48..., 32768 -> 959.51...
    assert_eq!(l.pixel(32767, 32767).0, 959);
    assert_eq!(l.pixel(32768, 32768).0, 960);
    // round(v * (side - 1) / 65535) for every v of a small side.
    let l = Layout::new(&[m(1, 0, 0, 3, 2)]).unwrap();
    for v in 0..=65535u16 {
        let want = (u64::from(v) * 2 * 2 + 65535) / (2 * 65535);
        assert_eq!(u64::from(l.pixel(v, 0).0), want, "{v}");
    }
    assert_eq!(l.centre(), (1, 0));
    // Side 1: always 0.
    let l = Layout::new(&[m(1, 5, 5, 1, 1)]).unwrap();
    assert_eq!(l.pixel(65535, 65535), (0, 0));
    assert_eq!(l.locate(0, 0), Some(p(1, 0, 0)));
}

#[test]
fn the_border_between_two_monitors() {
    // Side by side, the right one at a negative position.
    let l = Layout::new(&[m(2, 0, 0, 1920, 1080), m(1, -1280, 0, 1280, 1024)]).unwrap();
    assert_eq!(l.size(), (3200, 1080));
    assert_eq!(l.monitors()[0].stream, 1, "ordered by position");
    // Half open: x = 1279 is the last column of the left monitor, 1280 the
    // first of the right one.
    assert_eq!(l.locate(1279, 10), Some(p(1, 1279, 10)));
    assert_eq!(l.locate(1280, 10), Some(p(2, 0, 10)));
    assert_eq!(l.locate(3199, 1079), Some(p(2, 1919, 1079)));
}

#[test]
fn empty_zones_go_to_the_nearest_point() {
    // A small monitor next to a tall one: below the small one is empty.
    let l = Layout::new(&[m(1, 0, 0, 1000, 500), m(2, 1000, 0, 1000, 1000)]).unwrap();
    assert_eq!(l.size(), (2000, 1000));
    // Straight below the small monitor, far from the tall one: the bottom
    // row of the small one.
    assert_eq!(l.locate(100, 900), Some(p(1, 100, 499)));
    // Near the tall one: its left column.
    assert_eq!(l.locate(990, 900), Some(p(2, 0, 900)));
    // Equal distances: 999,999 is 500 below the small one and 1 left of the
    // tall one -> the tall one; 500,749: 250 below the small, 500 left of
    // the tall -> the small one.
    assert_eq!(l.locate(999, 999), Some(p(2, 0, 999)));
    assert_eq!(l.locate(500, 749), Some(p(1, 500, 499)));
    // A tie: monitors in steps, the point at the same squared distance from
    // both: the first in the order of the positions (top, then left).
    let l = Layout::new(&[m(1, 0, 0, 10, 10), m(2, 20, 20, 10, 10)]).unwrap();
    // (15, 15): to (9, 9) is 36 + 36, to (20, 20) is 25 + 25: the second.
    assert_eq!(l.locate(15, 15), Some(p(2, 0, 0)));
    // (14, 15) and (15, 14): (14,15) to (9,9) 25+36=61, to (20,20) 36+25=61:
    // a tie, the first.
    assert_eq!(l.locate(14, 15), Some(p(1, 9, 9)));
    // (29, 0): 400 from (9, 0) and 400 from (29, 20): the first.
    assert_eq!(l.locate(29, 0), Some(p(1, 9, 0)));
}

#[test]
fn among_equals_the_monitor_above_comes_first() {
    // A on the left but lower, B on the right but higher: (5, 4) is 36
    // from both; B comes first, top to bottom before left to right.
    let l = Layout::new(&[m(1, 0, 10, 10, 10), m(2, 11, 0, 10, 10)]).unwrap();
    assert_eq!(l.monitors()[0].stream, 2);
    assert_eq!(l.locate(5, 4), Some(p(2, 0, 4)));
}

#[test]
fn two_scales() {
    // A monitor of 3840x2160 at scale 2 is 1920x1080 logical, next to one of
    // 1920x1080 at scale 1: the rectangle is in logical pixels.
    let l = Layout::new(&[m(1, 0, 0, 1920, 1080), m(2, 1920, 0, 1920, 1080)]).unwrap();
    assert_eq!(l.size(), (3840, 1080));
    assert_eq!(l.pixel(65535, 0), (3839, 0));
    assert_eq!(l.locate(3839, 0), Some(p(2, 1919, 0)));
    // A scale of 1.5: 2560x1440 is 1707x960 logical, above a 1920x1080.
    let l = Layout::new(&[m(1, 0, 0, 1707, 960), m(2, 0, 960, 1920, 1080)]).unwrap();
    assert_eq!(l.size(), (1920, 2040));
    assert_eq!(l.locate(1800, 100), Some(p(1, 1706, 100)));
    assert_eq!(l.locate(1800, 960), Some(p(2, 1800, 0)));
}

#[test]
fn mouse_rel_is_clamped_into_the_rectangle() {
    let l = Layout::new(&[m(1, 0, 0, 100, 50)]).unwrap();
    assert_eq!(l.centre(), (49, 24));
    assert_eq!(l.moved((49, 24), -4096, 4096), (0, 49));
    assert_eq!(l.moved((49, 24), 4096, -4096), (99, 0));
    assert_eq!(l.moved((49, 24), 3, -2), (52, 22));
}

#[test]
fn layouts_that_are_refused() {
    assert!(Layout::new(&[]).is_err());
    assert!(Layout::new(&[m(1, 0, 0, 0, 10)]).is_err());
    assert!(Layout::new(&[m(1, 0, 0, 10, 0)]).is_err());
    assert!(Layout::new(&[m(1, 0, 0, 10, 10), m(2, 5, 5, 10, 10)]).is_err());
    assert!(Layout::new(&[m(1, 0, 0, 10, 10), m(2, 10, 0, 10, 10)]).is_ok());
    assert!(Layout::new(&[m(1, 0, 0, 40_000, 10), m(2, 40_000, 0, 40_000, 10)]).is_err());
}

#[test]
fn a_pixel_outside_the_rectangle_is_taken_at_its_edge() {
    // `locate` is public: a pixel far outside the rectangle (the callers
    // give pixels inside it) points where its nearest edge points, and the
    // distance never overflows.
    let l = Layout::new(&[
        m(1, i32::MIN, i32::MIN, 1920, 1080),
        m(2, i32::MIN + 1920, i32::MIN, 1280, 1024),
    ])
    .unwrap();
    assert_eq!(l.locate(u32::MAX, u32::MAX), Some(p(2, 1279, 1023)));
    assert_eq!(l.locate(u32::MAX, 0), Some(p(2, 1279, 0)));
    assert_eq!(l.locate(0, u32::MAX), Some(p(1, 0, 1079)));
    let (w, h) = l.size();
    assert_eq!(l.locate(w - 1, h - 1), l.locate(w + 5_000, h + 7));
}
