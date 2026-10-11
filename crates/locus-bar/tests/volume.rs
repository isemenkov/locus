#![allow(clippy::float_cmp, reason = "exact arithmetic on chosen values")]

use locus_bar::engine::VolumeCommand;
use locus_bar::providers::volume::{adjust, apply, linear, percent, set, shown};

#[test]
fn percent_is_the_cube_root() {
    assert_eq!(percent(1.0), 100);
    assert_eq!(percent(0.125), 50);
    assert_eq!(percent(0.0), 0);
    assert_eq!(percent(-1.0), 0);
    assert_eq!(percent(f32::NAN), 0);
    assert_eq!(percent(3.375), 150);
    assert_eq!(linear(50), 0.125);
    assert_eq!(linear(0), 0.0);
    for p in 0..=150 {
        assert_eq!(percent(linear(p)), p, "{p}");
    }
}

#[test]
fn steps_are_clamped() {
    assert_eq!(adjust(40, 5, 100), 45);
    assert_eq!(adjust(98, 5, 100), 100);
    assert_eq!(adjust(3, -5, 100), 0);
    assert_eq!(adjust(120, -5, 150), 115);
    assert_eq!(adjust(140, 5, 100), 100, "above max comes down to it");
    assert_eq!(adjust(u32::MAX, i32::MAX, 100), 100);
}

#[test]
fn mute_toggles_from_either_state() {
    let channels = [0.125, 0.125];
    assert_eq!(
        apply(&channels, false, VolumeCommand::ToggleMute),
        (channels.to_vec(), true)
    );
    assert_eq!(
        apply(&channels, true, VolumeCommand::ToggleMute),
        (channels.to_vec(), false)
    );
}

#[test]
fn channels_show_their_maximum_and_keep_their_balance() {
    let channels = [0.125, 0.0625];
    assert_eq!(shown(&channels), 50);
    let (louder, muted) = apply(
        &channels,
        true,
        VolumeCommand::Adjust {
            delta: 50,
            max: 100,
        },
    );
    assert!(muted, "a step does not unmute");
    assert_eq!(shown(&louder), 100);
    assert_eq!(louder[0] / louder[1], 2.0);
    assert_eq!(set(&[0.0, 0.0], 50), [0.125, 0.125]);
    assert_eq!(set(&[], 50), [0.125]);
}
