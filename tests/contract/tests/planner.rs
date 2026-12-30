//! Planner tests: frame alignment, content-keeping rules, modes, scope,
//! transitions, markers, batches and the 3,000-range planning budget.

use std::time::Instant;

use core_host::{
    plan_cut, verify_clips, ClipInfo, CutOperation, CutPlanInput, MarkerInfo, ScopeLimit,
    ScopeMode, Tick, TickRange, TrackConfig, TrackKind, TrackMode, TrackRef, TransitionInfo,
    UxpCutTransaction, TICKS_PER_SECOND, UXP_CUT_ACTION_LIMIT,
};

const TPF25: u64 = 10_160_640_000;

fn track(kind: TrackKind, index: u32) -> TrackRef {
    TrackRef { kind, index }
}

fn v(index: u32) -> TrackRef {
    track(TrackKind::Video, index)
}

fn a(index: u32) -> TrackRef {
    track(TrackKind::Audio, index)
}

fn frames(count: u64, tpf: u64) -> Tick {
    Tick(count * tpf)
}

fn clip(
    target: TrackRef,
    name: &str,
    start_frames: u64,
    end_frames: u64,
    in_frames: u64,
    tpf: u64,
) -> ClipInfo {
    ClipInfo {
        track: target,
        name: name.to_string(),
        start: frames(start_frames, tpf),
        end: frames(end_frames, tpf),
        in_point: frames(in_frames, tpf),
        out_point: frames(in_frames + end_frames - start_frames, tpf),
        speed: "1".to_string(),
        enabled: true,
        project_item: Some(name.to_string()),
    }
}

fn config(target: TrackRef, name: &str, locked: bool, mode: TrackMode) -> TrackConfig {
    TrackConfig {
        track: target,
        name: name.to_string(),
        locked,
        mode,
    }
}

fn input(clips: Vec<ClipInfo>, tracks: Vec<TrackConfig>, removals: Vec<TickRange>) -> CutPlanInput {
    CutPlanInput {
        sequence_id: "seq-test".to_string(),
        ticks_per_frame: TPF25,
        clips,
        tracks,
        transitions: Vec::new(),
        markers: Vec::new(),
        removals,
        scope: ScopeLimit {
            mode: ScopeMode::Entire,
            ranges: Vec::new(),
        },
        batch_range_limit: 100,
    }
}

#[test]
fn basic_plan_cuts_closes_gaps_and_verifies() {
    let clips = vec![
        clip(v(0), "v1", 0, 100, 0, TPF25),
        clip(a(0), "a1", 0, 100, 10, TPF25),
        clip(a(1), "a2", 0, 100, 20, TPF25),
    ];
    let tracks = vec![
        config(v(0), "Main", false, TrackMode::Follow),
        config(a(0), "Dialogue", false, TrackMode::Analyse),
        config(a(1), "Music", false, TrackMode::Untouched),
    ];
    let plan = plan_cut(&input(
        clips,
        tracks,
        vec![TickRange {
            start: frames(20, TPF25),
            end: frames(30, TPF25),
        }],
    ))
    .expect("plan");

    assert_eq!(plan.ranges.len(), 1);
    assert_eq!(plan.ranges[0].start, frames(20, TPF25));
    assert_eq!(plan.ranges[0].end, frames(30, TPF25));
    assert!(plan.operation_count > 0);
    assert!(!plan.batches.is_empty());

    // V1 and A1 are cut and compacted; A2 is unchanged.
    let v1: Vec<&ClipInfo> = plan
        .expected_clips
        .iter()
        .filter(|c| c.track == v(0))
        .collect();
    assert_eq!(v1.len(), 2);
    assert_eq!(v1[0].start, frames(0, TPF25));
    assert_eq!(v1[0].end, frames(20, TPF25));
    assert_eq!(v1[0].in_point, frames(0, TPF25));
    assert_eq!(v1[0].out_point, frames(20, TPF25));
    assert_eq!(v1[1].start, frames(20, TPF25));
    assert_eq!(v1[1].end, frames(90, TPF25));
    assert_eq!(v1[1].in_point, frames(30, TPF25));
    assert_eq!(v1[1].out_point, frames(100, TPF25));

    let a1: Vec<&ClipInfo> = plan
        .expected_clips
        .iter()
        .filter(|c| c.track == a(0))
        .collect();
    assert_eq!(a1.len(), 2);
    assert_eq!(a1[1].in_point, frames(40, TPF25));
    assert_eq!(a1[1].out_point, frames(110, TPF25));

    let a2: Vec<&ClipInfo> = plan
        .expected_clips
        .iter()
        .filter(|c| c.track == a(1))
        .collect();
    assert_eq!(a2.len(), 1);
    assert_eq!(a2[0].start, frames(0, TPF25));
    assert_eq!(a2[0].end, frames(100, TPF25));
    assert_eq!(a2[0].in_point, frames(20, TPF25));

    // Every active track gets identically timed razors and removes.
    let razor_times: Vec<u64> = plan.razor_times.iter().map(|tick| tick.0).collect();
    assert_eq!(razor_times, vec![frames(20, TPF25).0, frames(30, TPF25).0]);

    let expected_check = verify_clips(&plan.expected_clips, &plan.expected_clips);
    assert!(expected_check.passed);
    assert_eq!(expected_check.difference_count, 0);

    // Reordered read-back still matches; one changed row fails with a diff.
    let mut reversed = plan.expected_clips.clone();
    reversed.reverse();
    assert!(verify_clips(&plan.expected_clips, &reversed).passed);
    let mut wrong = plan.expected_clips.clone();
    wrong[0].end = Tick(wrong[0].end.0 + TPF25);
    let failed = verify_clips(&plan.expected_clips, &wrong);
    assert!(!failed.passed);
    assert!(failed.difference_count >= 1);
    assert!(!failed.sample_diffs.is_empty());
}

#[test]
fn follow_tracks_get_the_same_cut_times_as_analyse_tracks() {
    let clips = vec![
        clip(v(0), "v1", 0, 100, 0, TPF25),
        clip(a(0), "a1", 0, 100, 0, TPF25),
    ];
    let tracks = vec![
        config(v(0), "Main", false, TrackMode::Follow),
        config(a(0), "Dialogue", false, TrackMode::Analyse),
    ];
    let plan = plan_cut(&input(
        clips,
        tracks,
        vec![
            TickRange {
                start: frames(10, TPF25),
                end: frames(15, TPF25),
            },
            TickRange {
                start: frames(60, TPF25),
                end: frames(70, TPF25),
            },
        ],
    ))
    .expect("plan");
    let v1: Vec<(u64, u64)> = plan
        .expected_clips
        .iter()
        .filter(|c| c.track == v(0))
        .map(|c| (c.start.0, c.end.0))
        .collect();
    let a1: Vec<(u64, u64)> = plan
        .expected_clips
        .iter()
        .filter(|c| c.track == a(0))
        .map(|c| (c.start.0, c.end.0))
        .collect();
    assert_eq!(v1, a1);
    let op_ticks = |target: TrackRef| -> Vec<(u8, u64)> {
        plan.batches
            .iter()
            .flat_map(|batch| batch.operations.clone())
            .filter_map(|operation| match operation {
                CutOperation::Razor { track, at } if track == target => Some((0, at.0)),
                CutOperation::Remove { track, start, .. } if track == target => Some((1, start.0)),
                CutOperation::Move {
                    track, from_start, ..
                } if track == target => Some((2, from_start.0)),
                _ => None,
            })
            .collect()
    };
    assert_eq!(op_ticks(v(0)), op_ticks(a(0)));
    assert!(plan.expected_transitions.is_empty());
    assert!(!plan.batches.is_empty());
}

#[test]
fn extract_batches_run_back_to_front_with_active_expected_state() {
    let clips = vec![
        clip(v(0), "v1", 0, 100, 0, TPF25),
        clip(v(1), "locked", 0, 100, 0, TPF25),
        clip(a(0), "a1", 0, 100, 0, TPF25),
        clip(a(1), "untouched", 0, 100, 0, TPF25),
    ];
    let tracks = vec![
        config(v(0), "Main", false, TrackMode::Follow),
        config(v(1), "Locked", true, TrackMode::Follow),
        config(a(0), "Dialogue", false, TrackMode::Analyse),
        config(a(1), "Music", false, TrackMode::Untouched),
    ];
    let mut plan_input = input(
        clips,
        tracks,
        vec![
            TickRange {
                start: frames(20, TPF25),
                end: frames(30, TPF25),
            },
            TickRange {
                start: frames(60, TPF25),
                end: frames(66, TPF25),
            },
        ],
    );
    plan_input.batch_range_limit = 1;
    let plan = plan_cut(&plan_input).expect("plan");
    assert_eq!(plan.extract_operation_count, 6);
    assert_eq!(plan.extract_batches.len(), 2);
    assert_eq!(plan.extract_batches[0].ranges, vec![plan.ranges[1]]);
    assert_eq!(plan.extract_batches[1].ranges, vec![plan.ranges[0]]);
    for batch in &plan.extract_batches {
        let tracks: Vec<TrackRef> = batch.expected_before.iter().map(|row| row.track).collect();
        assert_eq!(tracks, vec![v(0), a(0)]);
    }
    let first = &plan.extract_batches[0].expected_before;
    assert_eq!(first[0].clip_count, 1);
    assert_eq!(first[0].first_start, Some(Tick(0)));
    assert_eq!(first[0].last_end, Some(frames(100, TPF25)));
    let second = &plan.extract_batches[1].expected_before;
    assert_eq!(second[0].clip_count, 2);
    assert_eq!(second[0].first_start, Some(Tick(0)));
    assert_eq!(second[0].last_end, Some(frames(94, TPF25)));
    assert_eq!(second[1].clip_count, 2);
    assert_eq!(second[1].last_end, Some(frames(94, TPF25)));
}

#[test]
fn untouched_and_locked_tracks_have_no_operations() {
    let clips = vec![
        clip(v(0), "v1", 0, 100, 0, TPF25),
        clip(v(1), "locked", 0, 100, 0, TPF25),
        clip(v(2), "untouched", 0, 100, 0, TPF25),
        clip(a(0), "dialogue", 0, 100, 0, TPF25),
        clip(a(1), "music", 0, 100, 0, TPF25),
        clip(a(2), "locked audio", 0, 100, 0, TPF25),
    ];
    let tracks = vec![
        config(v(0), "Main", false, TrackMode::Follow),
        config(v(1), "Locked", true, TrackMode::Follow),
        config(v(2), "Untouched", false, TrackMode::Untouched),
        config(a(0), "Dialogue", false, TrackMode::Analyse),
        config(a(1), "Music", false, TrackMode::Untouched),
        config(a(2), "Locked audio", true, TrackMode::Analyse),
    ];
    let plan = plan_cut(&input(
        clips.clone(),
        tracks,
        vec![TickRange {
            start: frames(20, TPF25),
            end: frames(30, TPF25),
        }],
    ))
    .expect("plan");
    let inactive = [v(1), v(2), a(1), a(2)];
    for operation in plan.batches.iter().flat_map(|batch| &batch.operations) {
        let target = match operation {
            CutOperation::Razor { track, .. }
            | CutOperation::Remove { track, .. }
            | CutOperation::Move { track, .. } => *track,
        };
        assert!(
            !inactive.contains(&target),
            "operation on inactive track: {operation:?}"
        );
    }
    for target in inactive {
        let before: Vec<&ClipInfo> = clips.iter().filter(|c| c.track == target).collect();
        let after: Vec<&ClipInfo> = plan
            .expected_clips
            .iter()
            .filter(|c| c.track == target)
            .collect();
        assert_eq!(before, after, "inactive track changed: {target:?}");
    }
}

#[test]
fn invalid_modes_are_rejected() {
    let clips = vec![clip(a(0), "a1", 0, 100, 0, TPF25)];
    let no_analyse = vec![config(a(0), "Dialogue", false, TrackMode::Follow)];
    assert!(plan_cut(&input(clips.clone(), no_analyse, Vec::new())).is_err());
    let locked_analyse = vec![config(a(0), "Dialogue", true, TrackMode::Analyse)];
    assert!(plan_cut(&input(clips, locked_analyse, Vec::new())).is_err());
    let video_analyse = vec![
        config(v(0), "Main", false, TrackMode::Analyse),
        config(a(0), "Dialogue", false, TrackMode::Analyse),
    ];
    let clips2 = vec![
        clip(v(0), "v1", 0, 100, 0, TPF25),
        clip(a(0), "a1", 0, 100, 0, TPF25),
    ];
    assert!(plan_cut(&input(clips2, video_analyse, Vec::new())).is_err());
    assert!(plan_cut(&input(
        vec![clip(a(0), "a1", 0, 100, 0, TPF25)],
        vec![config(a(0), "Dialogue", false, TrackMode::Analyse)],
        Vec::new(),
    ))
    .is_ok());
}

#[test]
fn ranges_are_frame_aligned_for_all_supported_rates() {
    let rates: [(u64, &str); 7] = [
        (10_160_640_000, "25"),
        (10_584_000_000, "24"),
        (8_467_200_000, "30"),
        (5_080_320_000, "50"),
        (4_237_833_600, "59.94"),
        (8_475_667_200, "29.97"),
        (10_594_584_000, "23.976"),
    ];
    for (tpf, label) in rates {
        // 1,000 frames timeline; raw range snapped half-up: starts 100.5 frames -> 101,
        // ends 200.5 frames - 1 tick -> 200.
        let clips = vec![
            clip(v(0), "v1", 0, 1000, 0, tpf),
            clip(a(0), "a1", 0, 1000, 0, tpf),
        ];
        let tracks = vec![
            config(v(0), "Main", false, TrackMode::Follow),
            config(a(0), "Dialogue", false, TrackMode::Analyse),
        ];
        let raw_start = 100 * tpf + tpf / 2;
        let raw_end = 200 * tpf + tpf / 2 - 1;
        let mut plan_input = input(
            clips,
            tracks,
            vec![TickRange {
                start: Tick(raw_start),
                end: Tick(raw_end),
            }],
        );
        plan_input.ticks_per_frame = tpf;
        let plan = plan_cut(&plan_input).expect(label);
        assert_eq!(plan.ranges.len(), 1, "rate {label}");
        assert_eq!(plan.ranges[0].start.0 % tpf, 0, "start aligned for {label}");
        assert_eq!(plan.ranges[0].end.0 % tpf, 0, "end aligned for {label}");
        assert_eq!(
            plan.ranges[0].start,
            Tick(101 * tpf),
            "start snap for {label}"
        );
        assert_eq!(plan.ranges[0].end, Tick(200 * tpf), "end snap for {label}");
        for clip in &plan.expected_clips {
            assert_eq!(clip.start.0 % tpf, 0, "clip start aligned for {label}");
            assert_eq!(clip.end.0 % tpf, 0, "clip end aligned for {label}");
        }
    }
}

#[test]
fn nonzero_timeline_offset_still_snaps_to_frame_grid() {
    let offset = 1000 * TPF25;
    let mut clips = vec![
        clip(v(0), "v1", 0, 100, 0, TPF25),
        clip(a(0), "a1", 0, 100, 0, TPF25),
    ];
    // Overlapping video clip shifted to a non-zero start offset (frame grid).
    clips[0].start = Tick(offset);
    clips[0].end = Tick(offset + 100 * TPF25);
    clips[1].start = Tick(offset);
    clips[1].end = Tick(offset + 100 * TPF25);
    let tracks = vec![
        config(v(0), "Main", false, TrackMode::Follow),
        config(a(0), "Dialogue", false, TrackMode::Analyse),
    ];
    let mut plan_input = input(
        clips,
        tracks,
        vec![TickRange {
            start: Tick(offset + 20 * TPF25 + 1),
            end: Tick(offset + 30 * TPF25 + TPF25 / 2),
        }],
    );
    plan_input.ticks_per_frame = TPF25;
    let plan = plan_cut(&plan_input).expect("plan");
    assert_eq!(plan.ranges[0].start, Tick(offset + 20 * TPF25));
    assert_eq!(plan.ranges[0].end, Tick(offset + 31 * TPF25));
}

#[test]
fn scope_limits_the_removal_ranges() {
    let clips = vec![
        clip(v(0), "v1", 0, 100, 0, TPF25),
        clip(a(0), "a1", 0, 100, 0, TPF25),
    ];
    let tracks = vec![
        config(v(0), "Main", false, TrackMode::Follow),
        config(a(0), "Dialogue", false, TrackMode::Analyse),
    ];
    let removals = vec![
        TickRange {
            start: frames(10, TPF25),
            end: frames(20, TPF25),
        },
        TickRange {
            start: frames(50, TPF25),
            end: frames(60, TPF25),
        },
    ];

    let mut inout = input(clips.clone(), tracks.clone(), removals.clone());
    inout.scope = ScopeLimit {
        mode: ScopeMode::InOut,
        ranges: vec![TickRange {
            start: frames(15, TPF25),
            end: frames(55, TPF25),
        }],
    };
    let plan = plan_cut(&inout).expect("inout");
    assert_eq!(plan.ranges.len(), 2);
    assert_eq!(plan.ranges[0].start, frames(15, TPF25));
    assert_eq!(plan.ranges[0].end, frames(20, TPF25));
    assert_eq!(plan.ranges[1].start, frames(50, TPF25));
    assert_eq!(plan.ranges[1].end, frames(55, TPF25));

    let mut selected = input(clips.clone(), tracks.clone(), removals.clone());
    selected.scope = ScopeLimit {
        mode: ScopeMode::Selected,
        ranges: vec![
            TickRange {
                start: frames(0, TPF25),
                end: frames(12, TPF25),
            },
            TickRange {
                start: frames(70, TPF25),
                end: frames(90, TPF25),
            },
        ],
    };
    let plan = plan_cut(&selected).expect("selected");
    assert_eq!(plan.ranges.len(), 1);
    assert_eq!(plan.ranges[0].start, frames(10, TPF25));
    assert_eq!(plan.ranges[0].end, frames(12, TPF25));

    let mut empty = input(clips, tracks, removals);
    empty.scope = ScopeLimit {
        mode: ScopeMode::InOut,
        ranges: Vec::new(),
    };
    let plan = plan_cut(&empty).expect("empty scope");
    assert!(plan.ranges.is_empty());
    assert!(plan.batches.is_empty());
}

#[test]
fn transitions_and_markers_follow_the_expected_table() {
    let clips = vec![
        clip(v(0), "v1", 0, 1000, 0, TPF25),
        clip(a(0), "a1", 0, 1000, 0, TPF25),
    ];
    let tracks = vec![
        config(v(0), "Main", false, TrackMode::Follow),
        config(a(0), "Dialogue", false, TrackMode::Analyse),
    ];
    let mut plan_input = input(
        clips,
        tracks,
        vec![
            TickRange {
                start: frames(100, TPF25),
                end: frames(150, TPF25),
            },
            TickRange {
                start: frames(500, TPF25),
                end: frames(550, TPF25),
            },
        ],
    );
    plan_input.transitions = vec![
        // Unchanged: before both removals.
        TransitionInfo {
            track: v(0),
            name: "Cross Dissolve".to_string(),
            start: frames(20, TPF25),
            end: frames(40, TPF25),
        },
        // Inside the first removed range: dropped.
        TransitionInfo {
            track: v(0),
            name: "Dip to Black".to_string(),
            start: frames(120, TPF25),
            end: frames(140, TPF25),
        },
        // Crosses the end of the first removal: dropped (overlap).
        TransitionInfo {
            track: a(0),
            name: "Constant Power".to_string(),
            start: frames(145, TPF25),
            end: frames(155, TPF25),
        },
        // Moved by the first removal only: 200..220 minus 50 frames.
        TransitionInfo {
            track: v(0),
            name: "Cross Dissolve".to_string(),
            start: frames(200, TPF25),
            end: frames(220, TPF25),
        },
    ];
    plan_input.markers = vec![
        MarkerInfo {
            name: "Before".to_string(),
            comments: "before".to_string(),
            start: frames(10, TPF25),
        },
        MarkerInfo {
            name: "Intro".to_string(),
            comments: "inside".to_string(),
            start: frames(120, TPF25),
        },
        MarkerInfo {
            name: "Mid".to_string(),
            comments: "moved".to_string(),
            start: frames(300, TPF25),
        },
        MarkerInfo {
            name: "Late".to_string(),
            comments: "moved twice".to_string(),
            start: frames(600, TPF25),
        },
        MarkerInfo {
            name: "Gone".to_string(),
            comments: "inside second".to_string(),
            start: frames(520, TPF25),
        },
    ];
    let plan = plan_cut(&plan_input).expect("plan");
    let dropped_names: Vec<&str> = plan
        .transitions
        .dropped
        .iter()
        .map(|t| t.name.as_str())
        .collect();
    assert_eq!(dropped_names, vec!["Dip to Black", "Constant Power"]);
    assert_eq!(plan.transitions.unchanged.len(), 1);
    assert_eq!(plan.transitions.unchanged[0].start, frames(20, TPF25));
    assert_eq!(plan.transitions.add.len(), 1);
    let added = &plan.transitions.add[0];
    assert_eq!(added.name, "Cross Dissolve");
    assert_eq!(added.start, frames(150, TPF25));
    assert_eq!(added.end, frames(170, TPF25));
    assert_eq!(added.target_start, frames(170, TPF25));
    let removed_starts: Vec<u64> = plan.transitions.remove.iter().map(|t| t.start.0).collect();
    assert_eq!(
        removed_starts,
        vec![
            frames(120, TPF25).0,
            frames(145, TPF25).0,
            frames(200, TPF25).0
        ]
    );
    // Expected transitions after the cut: unchanged one plus the mapped one.
    assert_eq!(plan.expected_transitions.len(), 2);
    assert_eq!(plan.expected_transitions[1].start, frames(150, TPF25));
    assert_eq!(plan.expected_transitions[1].end, frames(170, TPF25));

    let delete_names: Vec<&str> = plan
        .markers
        .deletes
        .iter()
        .map(|m| m.name.as_str())
        .collect();
    assert_eq!(delete_names, vec!["Intro", "Gone"]);
    let move_pairs: Vec<(&str, u64, u64)> = plan
        .markers
        .moves
        .iter()
        .map(|m| (m.name.as_str(), m.from.0, m.to.0))
        .collect();
    assert_eq!(
        move_pairs,
        vec![
            ("Mid", frames(300, TPF25).0, frames(250, TPF25).0),
            ("Late", frames(600, TPF25).0, frames(500, TPF25).0),
        ]
    );
    let marker_names: Vec<&str> = plan
        .expected_markers
        .iter()
        .map(|m| m.name.as_str())
        .collect();
    assert_eq!(marker_names, vec!["Before", "Mid", "Late"]);
    assert_eq!(plan.expected_markers[0].start, frames(10, TPF25));
}

#[test]
fn existing_gaps_are_preserved_and_cut_gaps_are_closed() {
    let clips = vec![
        // V1 has existing gaps 20..30 and 50..60.
        clip(v(0), "v1-a", 0, 20, 0, TPF25),
        clip(v(0), "v1-b", 30, 50, 0, TPF25),
        clip(v(0), "v1-c", 60, 100, 0, TPF25),
        // A1 is continuous.
        clip(a(0), "a1", 0, 100, 0, TPF25),
    ];
    let tracks = vec![
        config(v(0), "Main", false, TrackMode::Follow),
        config(a(0), "Dialogue", false, TrackMode::Analyse),
    ];
    let plan = plan_cut(&input(
        clips,
        tracks,
        vec![
            // Covers the tail of v1-a and the empty gap after it.
            TickRange {
                start: frames(10, TPF25),
                end: frames(30, TPF25),
            },
            // Inside v1-c and A1.
            TickRange {
                start: frames(70, TPF25),
                end: frames(80, TPF25),
            },
        ],
    ))
    .expect("plan");
    let v1: Vec<&ClipInfo> = plan
        .expected_clips
        .iter()
        .filter(|c| c.track == v(0))
        .collect();
    // Global ripple: b[30..50] shifts by both removed ranges before 30
    // (10..30 = 20 frames) -> [10..30]; c[60..70] shifts by 20 -> [40..50];
    // c[80..100] shifts by 30 -> [50..70].
    assert_eq!(v1.len(), 4);
    let bounds: Vec<(u64, u64)> = v1
        .iter()
        .map(|c| ((c.start.0 / TPF25), (c.end.0 / TPF25)))
        .collect();
    assert_eq!(bounds, vec![(0, 10), (10, 30), (40, 50), (50, 70)]);
    // The existing gap 50..60 survives as 30..40 (10 frames); gap 20..30 was
    // inside the removal range so it is removed; the two pieces of v1-c are
    // contiguous (no cut-created gap).
    let gap_sum = |rows: &[&ClipInfo]| -> u64 {
        rows.windows(2)
            .map(|pair| pair[1].start.0.saturating_sub(pair[0].end.0))
            .sum::<u64>()
            / TPF25
    };
    assert_eq!(gap_sum(&v1), 10);
    assert_eq!(v1[3].start, v1[2].end);
    let a1: Vec<&ClipInfo> = plan
        .expected_clips
        .iter()
        .filter(|c| c.track == a(0))
        .collect();
    assert_eq!(a1.len(), 3);
    // A1 continuous: kept 0..10, 30..70, 80..100 compacted by 20/30 -> 0..10, 10..50, 50..70.
    assert_eq!(
        a1.iter()
            .map(|c| (c.start.0 / TPF25, c.end.0 / TPF25))
            .collect::<Vec<_>>(),
        vec![(0, 10), (10, 50), (50, 70)]
    );
    // No cut-created gap on A1.
    for pair in a1.windows(2) {
        assert_eq!(pair[0].end, pair[1].start);
    }
}

fn uxp_transaction_track(transaction: &UxpCutTransaction) -> TrackRef {
    match transaction {
        UxpCutTransaction::Clone { track, .. }
        | UxpCutTransaction::RemoveOriginals { track, .. }
        | UxpCutTransaction::SetEnd { track, .. }
        | UxpCutTransaction::SetOut { track, .. }
        | UxpCutTransaction::SetIn { track, .. }
        | UxpCutTransaction::Move { track, .. } => *track,
    }
}

fn uxp_transaction_len(transaction: &UxpCutTransaction) -> usize {
    match transaction {
        UxpCutTransaction::Clone { items, .. } => items.len(),
        UxpCutTransaction::RemoveOriginals { items, .. } => items.len(),
        UxpCutTransaction::SetEnd { items, .. } => items.len(),
        UxpCutTransaction::SetOut { items, .. } => items.len(),
        UxpCutTransaction::SetIn { items, .. } => items.len(),
        UxpCutTransaction::Move { items, .. } => items.len(),
    }
}

/// Simulate one UXP transaction with the host's item-edit semantics.
fn apply_uxp_transaction(clips: &mut Vec<ClipInfo>, transaction: &UxpCutTransaction) {
    let find_start = |clips: &Vec<ClipInfo>, track: TrackRef, start: Tick| -> usize {
        clips
            .iter()
            .position(|clip| clip.track == track && clip.start == start)
            .unwrap_or_else(|| panic!("missing item at {start:?} on {track:?}"))
    };
    match transaction {
        UxpCutTransaction::Clone { track, items } => {
            for item in items {
                let source = clips
                    .iter()
                    .find(|clip| clip.track == *track && clip.start == item.source_start)
                    .cloned()
                    .unwrap_or_else(|| panic!("missing clone source at {:?}", item.source_start));
                let delta = item.scratch_start.0 as i128 - item.source_start.0 as i128;
                let mut cloned = source;
                cloned.start = item.scratch_start;
                cloned.end = Tick((cloned.end.0 as i128 + delta) as u64);
                clips.push(cloned);
            }
        }
        UxpCutTransaction::RemoveOriginals { track, items } => {
            for item in items {
                let index = clips
                    .iter()
                    .position(|clip| {
                        clip.track == *track && clip.start == item.start && clip.end == item.end
                    })
                    .unwrap_or_else(|| panic!("missing original {:?} on {track:?}", item.start));
                clips.remove(index);
            }
        }
        UxpCutTransaction::SetEnd { track, items } => {
            for item in items {
                let index = find_start(clips, *track, item.clip_start);
                clips[index].end = item.end;
            }
        }
        UxpCutTransaction::SetOut { track, items } => {
            for item in items {
                let index = find_start(clips, *track, item.clip_start);
                let clip = &mut clips[index];
                clip.out_point = item.out_point;
                let length = clip.out_point.0.saturating_sub(clip.in_point.0);
                clip.end = Tick(clip.start.0.saturating_add(length));
            }
        }
        UxpCutTransaction::SetIn { track, items } => {
            for item in items {
                let index = find_start(clips, *track, item.clip_start);
                let clip = &mut clips[index];
                let shift = item
                    .in_point
                    .0
                    .checked_sub(clip.in_point.0)
                    .unwrap_or_else(|| panic!("negative setIn shift on {track:?}"));
                clip.in_point = item.in_point;
                clip.start = Tick(clip.start.0.saturating_add(shift));
            }
        }
        UxpCutTransaction::Move { track, items } => {
            for item in items {
                let index = find_start(clips, *track, item.clip_start);
                let clip = &mut clips[index];
                clip.start = Tick((clip.start.0 as i128 + item.delta as i128) as u64);
                clip.end = Tick((clip.end.0 as i128 + item.delta as i128) as u64);
            }
        }
    }
}

fn assert_uxp_plan_matches(plan: &core_host::CutPlan, original_clips: &[ClipInfo]) {
    let mut clips = original_clips.to_vec();
    for (expected_index, batch) in plan.uxp_batches.iter().enumerate() {
        assert_eq!(batch.index, expected_index as u32);
        assert_eq!(
            batch.action_count as usize,
            uxp_transaction_len(&batch.transaction)
        );
        assert!(batch.action_count >= 1);
        assert!(
            batch.action_count <= UXP_CUT_ACTION_LIMIT,
            "batch {} has {} actions (limit {})",
            batch.index,
            batch.action_count,
            UXP_CUT_ACTION_LIMIT
        );
        let track = uxp_transaction_track(&batch.transaction);
        assert_eq!(batch.expected_before.len(), 1);
        assert_eq!(batch.expected_before[0].track, track);
        let actual_count = clips.iter().filter(|clip| clip.track == track).count() as u32;
        assert_eq!(
            actual_count, batch.expected_before[0].clip_count,
            "expected_before mismatch on batch {}",
            batch.index
        );
        let actual_first = clips
            .iter()
            .filter(|clip| clip.track == track)
            .map(|clip| clip.start)
            .min();
        let actual_last = clips
            .iter()
            .filter(|clip| clip.track == track)
            .map(|clip| clip.end)
            .max();
        assert_eq!(
            batch.expected_before[0].first_start, actual_first,
            "expected firstStart mismatch on batch {}",
            batch.index
        );
        assert_eq!(
            batch.expected_before[0].last_end, actual_last,
            "expected lastEnd mismatch on batch {}",
            batch.index
        );
        apply_uxp_transaction(&mut clips, &batch.transaction);
    }
    let verification = verify_clips(&plan.expected_clips, &clips);
    assert!(
        verification.passed,
        "UXP simulation did not match expected clips: {} differences: {:?}",
        verification.difference_count, verification.sample_diffs
    );
    assert_eq!(clips.len(), plan.expected_clips.len());
    assert_eq!(
        plan.uxp_action_count as usize,
        plan.uxp_batches
            .iter()
            .map(|batch| batch.action_count as usize)
            .sum::<usize>()
    );
}

#[test]
fn uxp_plan_keeps_originals_and_clones_only_extras() {
    let clips = vec![
        clip(v(0), "v1", 0, 100, 0, TPF25),
        clip(a(0), "a1", 0, 100, 10, TPF25),
        clip(a(1), "a2", 0, 100, 20, TPF25),
    ];
    let tracks = vec![
        config(v(0), "Main", false, TrackMode::Follow),
        config(a(0), "Dialogue", false, TrackMode::Analyse),
        config(a(1), "Music", false, TrackMode::Untouched),
    ];
    let plan = plan_cut(&input(
        clips.clone(),
        tracks,
        vec![TickRange {
            start: frames(20, TPF25),
            end: frames(30, TPF25),
        }],
    ))
    .expect("plan");
    // Two active tracks, each original split into two kept pieces: one
    // original first piece + one extra clone per track.
    assert_eq!(plan.uxp_kept_originals, 2);
    assert_eq!(plan.uxp_cloned_pieces, 2);
    assert_eq!(plan.uxp_removed_originals, 0);
    assert!(plan.uxp_batches.len() >= 2);
    for batch in &plan.uxp_batches {
        let track = uxp_transaction_track(&batch.transaction);
        let expected_track = match track.kind {
            TrackKind::Video => v(0),
            TrackKind::Audio => a(0),
        };
        assert_eq!(track, expected_track);
    }
    assert_uxp_plan_matches(&plan, &clips);

    // No clone transaction may name an original as a clone target source other
    // than a source clip; exactly one clone per extra piece.
    let cloned: Vec<_> = plan
        .uxp_batches
        .iter()
        .filter_map(|batch| match &batch.transaction {
            UxpCutTransaction::Clone { items, track } => Some(
                items
                    .iter()
                    .map(|item| (*track, item.clone()))
                    .collect::<Vec<_>>(),
            ),
            _ => None,
        })
        .flatten()
        .collect();
    assert_eq!(cloned.len(), plan.uxp_cloned_pieces as usize);
}

#[test]
fn uxp_plan_chunks_every_transaction_at_hundred_actions() {
    // 1 clip split by 230 small ranges: one original kept piece plus 230
    // extra clones, so clone, trim and move phases each need multiple <=100
    // action transactions.
    let tpf = TPF25;
    let ranges: Vec<TickRange> = (0..230_u64)
        .map(|index| {
            let start = 30 + index * 20;
            TickRange {
                start: frames(start, tpf),
                end: frames(start + 5, tpf),
            }
        })
        .collect();
    let clips = vec![clip(v(0), "v1", 0, 5000, 0, tpf)];
    let tracks = vec![
        config(v(0), "Main", false, TrackMode::Follow),
        config(a(0), "Dialogue", false, TrackMode::Analyse),
    ];
    let mut clips = clips;
    clips.push(clip(a(0), "a1", 0, 5000, 0, tpf));
    let plan = plan_cut(&input(clips.clone(), tracks, ranges)).expect("plan");
    assert_eq!(plan.uxp_kept_originals, 2);
    assert_eq!(plan.uxp_cloned_pieces, 230 * 2);
    let mut by_kind_actions: Vec<(String, u32)> = plan
        .uxp_batches
        .iter()
        .map(|batch| {
            let kind = match &batch.transaction {
                UxpCutTransaction::Clone { .. } => "clone",
                UxpCutTransaction::RemoveOriginals { .. } => "removeOriginals",
                UxpCutTransaction::SetEnd { .. } => "setEnd",
                UxpCutTransaction::SetOut { .. } => "setOut",
                UxpCutTransaction::SetIn { .. } => "setIn",
                UxpCutTransaction::Move { .. } => "move",
            };
            (kind.to_string(), batch.action_count)
        })
        .collect();
    by_kind_actions.sort();
    assert!(
        plan.uxp_batches
            .iter()
            .all(|batch| batch.action_count <= UXP_CUT_ACTION_LIMIT),
        "every transaction must be capped at 100 actions"
    );
    // 230 extras on each of two tracks produce multi-chunk clone phases.
    let clone_batches = plan
        .uxp_batches
        .iter()
        .filter(|batch| matches!(batch.transaction, UxpCutTransaction::Clone { .. }))
        .count();
    assert!(
        clone_batches >= 6,
        "expected multi-chunk clones, got {clone_batches}"
    );
    // Dependent trims and moves are separate transactions per track.
    let first_transaction = &plan.uxp_batches[0].transaction;
    assert!(matches!(first_transaction, UxpCutTransaction::Clone { .. }));
    assert_uxp_plan_matches(&plan, &clips);
}

#[test]
fn uxp_plan_removes_fully_removed_originals_and_trims_heads() {
    let clips = vec![
        clip(v(0), "head", 0, 100, 0, TPF25),
        clip(a(0), "closed", 10, 20, 0, TPF25),
        clip(a(1), "a1", 0, 100, 0, TPF25),
    ];
    let tracks = vec![
        config(v(0), "Main", false, TrackMode::Follow),
        config(a(0), "Closed", false, TrackMode::Analyse),
        config(a(1), "Dialogue", false, TrackMode::Analyse),
    ];
    let plan = plan_cut(&input(
        clips.clone(),
        tracks,
        vec![
            TickRange {
                start: frames(0, TPF25),
                end: frames(30, TPF25),
            },
            TickRange {
                start: frames(60, TPF25),
                end: frames(70, TPF25),
            },
        ],
    ))
    .expect("plan");
    assert_eq!(plan.uxp_removed_originals, 1);
    assert!(plan.uxp_batches.iter().any(|batch| matches!(
        &batch.transaction,
        UxpCutTransaction::RemoveOriginals { track, items }
            if *track == a(0)
                && items.len() == 1
                && items[0].start == frames(10, TPF25)
                && items[0].end == frames(20, TPF25)
    )));
    // The head clip keeps its original as the first kept piece and head-trims it.
    assert!(plan.uxp_batches.iter().any(|batch| matches!(
        &batch.transaction,
        UxpCutTransaction::SetIn { track, items }
            if *track == v(0) && items.iter().any(|item| item.clip_start == frames(0, TPF25))
    )));
    assert_uxp_plan_matches(&plan, &clips);
}

#[test]
fn random_plans_keep_invariants() {
    let mut seed = 0x1234_5678_u64;
    let mut next = |bound: u64| -> u64 {
        seed = seed
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (seed >> 33) % bound.max(1)
    };
    for iteration in 0..25 {
        let mut clips = Vec::new();
        let mut cursor = 0_u64;
        // Three contiguous clips with gaps on V1.
        for index in 0..3 {
            let gap = 5 + next(10);
            cursor += gap;
            let length = 20 + next(40);
            clips.push(clip(
                v(0),
                &format!("v{index}"),
                cursor,
                cursor + length,
                0,
                TPF25,
            ));
            cursor += length;
        }
        let total = cursor + 10;
        // A1 has two clips with a gap.
        clips.push(clip(a(0), "a1", 0, total / 2, 0, TPF25));
        clips.push(clip(a(0), "a2", total / 2 + 7, total, 0, TPF25));
        clips.push(clip(a(1), "music", 0, total, 0, TPF25));
        clips.push(clip(v(1), "locked", 0, total, 0, TPF25));
        let tracks = vec![
            config(v(0), "Main", false, TrackMode::Follow),
            config(v(1), "Locked", true, TrackMode::Follow),
            config(a(0), "Dialogue", false, TrackMode::Analyse),
            config(a(1), "Music", false, TrackMode::Untouched),
        ];
        let mut removals = Vec::new();
        let mut pos = 3 + next(5);
        for _ in 0..5 {
            let length = 1 + next(6);
            if pos + length >= total {
                break;
            }
            removals.push(TickRange {
                start: frames(pos, TPF25),
                end: frames(pos + length, TPF25),
            });
            pos += length + 2 + next(8);
        }
        let mut plan_input = input(clips.clone(), tracks, removals);
        plan_input.batch_range_limit = 1 + (next(4) as u32);
        let plan = plan_cut(&plan_input).expect("random plan");
        // Frame alignment and merged ranges.
        for range in &plan.ranges {
            assert_eq!(range.start.0 % TPF25, 0);
            assert_eq!(range.end.0 % TPF25, 0);
            assert!(range.end > range.start);
        }
        for pair in plan.ranges.windows(2) {
            assert!(pair[0].end < pair[1].start, "ranges merged and sorted");
        }
        // No overlaps and positive lengths on every track.
        for (track_kind, count) in [(TrackKind::Video, 2), (TrackKind::Audio, 2)] {
            for index in 0..count {
                let target = track(track_kind, index);
                let rows: Vec<&ClipInfo> = plan
                    .expected_clips
                    .iter()
                    .filter(|c| c.track == target)
                    .collect();
                for pair in rows.windows(2) {
                    assert!(
                        pair[0].end <= pair[1].start,
                        "overlap on {target:?} iteration {iteration}"
                    );
                }
                for row in rows {
                    assert!(row.end > row.start);
                }
            }
        }
        // Locked and untouched unchanged.
        for target in [v(1), a(1)] {
            let before: Vec<&ClipInfo> = clips.iter().filter(|c| c.track == target).collect();
            let after: Vec<&ClipInfo> = plan
                .expected_clips
                .iter()
                .filter(|c| c.track == target)
                .collect();
            assert_eq!(before, after);
        }
        // Batches are grouped by the configured range limit and cover every op.
        let total_ops: usize = plan.batches.iter().map(|b| b.operations.len()).sum();
        assert_eq!(total_ops as u32, plan.operation_count);
        let limit = plan_input.batch_range_limit as usize;
        assert!(plan.batches.len() <= plan.ranges.len().div_ceil(limit).max(1));
        for batch in &plan.batches {
            assert!(!batch.operations.is_empty());
        }
        // Active tracks have no gap the cut itself created: total gap duration
        // after the cut equals the original gaps outside removed content.
        for target in [v(0), a(0)] {
            let baseline: Vec<&ClipInfo> = clips.iter().filter(|c| c.track == target).collect();
            let after: Vec<&ClipInfo> = plan
                .expected_clips
                .iter()
                .filter(|c| c.track == target)
                .collect();
            let gap_before: u64 = baseline
                .windows(2)
                .map(|pair| pair[1].start.0.saturating_sub(pair[0].end.0))
                .sum();
            let gap_after: u64 = after
                .windows(2)
                .map(|pair| pair[1].start.0.saturating_sub(pair[0].end.0))
                .sum();
            assert!(
                gap_after <= gap_before,
                "cut added a gap on {target:?}: {gap_after} > {gap_before}"
            );
        }
        // Every generated UXP plan simulates to the same expected clip list,
        // caps every transaction at 100 actions and guards the touched track.
        assert_uxp_plan_matches(&plan, &clips);
        for batch in &plan.uxp_batches {
            let target = uxp_transaction_track(&batch.transaction);
            assert!(
                target == v(0) || target == a(0),
                "UXP batch touched inactive {target:?}"
            );
        }
    }
}

#[test]
fn three_thousand_ranges_plan_within_200_ms() {
    let duration_frames = 22_500_u64; // 900 s at 25 fps
    let clips = vec![
        clip(v(0), "v1", 0, duration_frames, 0, TPF25),
        clip(a(0), "a1", 0, duration_frames, 0, TPF25),
    ];
    let tracks = vec![
        config(v(0), "Main", false, TrackMode::Follow),
        config(a(0), "Dialogue", false, TrackMode::Analyse),
    ];
    let mut removals = Vec::with_capacity(3_000);
    for index in 0..3_000_u64 {
        let start_ms = 200 + 300 * index;
        let end_ms = 300 + 300 * index;
        removals.push(TickRange {
            start: Tick::from_ms(start_ms),
            end: Tick::from_ms(end_ms),
        });
    }
    let mut plan_input = input(clips, tracks, removals);
    plan_input.batch_range_limit = 100;
    let mut samples_ms = Vec::with_capacity(5);
    let mut plan = None;
    for _ in 0..5 {
        let started = Instant::now();
        plan = Some(plan_cut(&plan_input).expect("3000 plan"));
        samples_ms.push(started.elapsed().as_millis());
    }
    let plan = plan.expect("3000 plan");
    assert_eq!(plan.ranges.len(), 3_000);
    assert!(plan.operation_count > 10_000);
    assert!(plan.expected_clips.len() > 5_000);
    assert_eq!(plan.batches.len(), 30);
    assert!(plan.uxp_action_count > 10_000);
    assert!(!plan.uxp_batches.is_empty());
    assert!(plan
        .uxp_batches
        .iter()
        .all(|batch| batch.action_count <= UXP_CUT_ACTION_LIMIT));
    assert!(
        samples_ms.iter().all(|ms| *ms < 1_000),
        "one of 5 planner runs exceeded 1 s: {:?}",
        samples_ms
    );
    samples_ms.sort_unstable();
    let median_ms = samples_ms[samples_ms.len() / 2];
    assert!(
        median_ms <= 200,
        "3,000 ranges planned in median {} ms over 5 runs {:?} (limit 200 ms)",
        median_ms,
        samples_ms
    );
    let _ = TICKS_PER_SECOND;
}

#[test]
fn host_span_difference_keeps_host_split_source_points() {
    // Premiere native Generator clips (for example Graphic) have a source
    // span one frame longer than their timeline span. Host razor keeps that
    // difference on the left piece's out point and counts the right in point
    // from the original in point; the planner expected list follows it.
    let mut graphic = clip(v(0), "Graphic", 0, 100, 1_000, TPF25);
    graphic.out_point = Tick(graphic.out_point.0 + TPF25);
    let clips = vec![graphic, clip(a(0), "a1", 0, 100, 0, TPF25)];
    let tracks = vec![
        config(v(0), "Main", false, TrackMode::Follow),
        config(a(0), "Dialogue", false, TrackMode::Analyse),
    ];
    let plan = plan_cut(&input(
        clips,
        tracks,
        vec![TickRange {
            start: frames(20, TPF25),
            end: frames(30, TPF25),
        }],
    ))
    .expect("plan");
    let pieces: Vec<&ClipInfo> = plan
        .expected_clips
        .iter()
        .filter(|clip| clip.track == v(0))
        .collect();
    assert_eq!(pieces.len(), 2);
    assert_eq!(
        (pieces[0].start, pieces[0].end),
        (frames(0, TPF25), frames(20, TPF25))
    );
    assert_eq!(pieces[0].in_point, frames(1_000, TPF25));
    assert_eq!(pieces[0].out_point, frames(1_021, TPF25));
    assert_eq!(
        (pieces[1].start, pieces[1].end),
        (frames(20, TPF25), frames(90, TPF25))
    );
    assert_eq!(pieces[1].in_point, frames(1_030, TPF25));
    assert_eq!(pieces[1].out_point, frames(1_101, TPF25));
    assert!(verify_clips(&plan.expected_clips, &plan.expected_clips).passed);
}

#[test]
fn batches_carry_expected_state_before_each_step() {
    let clips = vec![
        clip(v(0), "v1", 0, 100, 0, TPF25),
        clip(a(0), "a1", 0, 100, 0, TPF25),
    ];
    let tracks = vec![
        config(v(0), "Main", false, TrackMode::Follow),
        config(a(0), "Dialogue", false, TrackMode::Analyse),
    ];
    let mut plan_input = input(
        clips,
        tracks,
        vec![
            TickRange {
                start: frames(20, TPF25),
                end: frames(30, TPF25),
            },
            TickRange {
                start: frames(60, TPF25),
                end: frames(70, TPF25),
            },
        ],
    );
    plan_input.batch_range_limit = 1;
    let plan = plan_cut(&plan_input).expect("plan");
    assert_eq!(plan.batches.len(), 2);
    for (index, batch) in plan.batches.iter().enumerate() {
        assert_eq!(batch.index as usize, index);
        assert!(!batch.expected_before.is_empty());
        for expectation in &batch.expected_before {
            assert!(expectation.clip_count > 0);
        }
    }
    let first_v1 = plan.batches[0]
        .expected_before
        .iter()
        .find(|e| e.track == v(0))
        .expect("v1 expectation");
    assert_eq!(first_v1.clip_count, 1);
    let last_v1_batch = plan
        .batches
        .iter()
        .rev()
        .find(|batch| {
            batch.operations.iter().any(
                |operation| matches!(operation, CutOperation::Move { track, .. } if *track == v(0)),
            )
        })
        .expect("v1 move batch");
    assert_eq!(last_v1_batch.index, 1);
    let last_v1 = last_v1_batch
        .expected_before
        .iter()
        .find(|e| e.track == v(0))
        .expect("last v1 expectation");
    assert_eq!(last_v1.clip_count, 2);
}

#[test]
fn ranges_batch_by_range_limit_and_moves_follow_boundaries() {
    let clips = vec![
        clip(v(0), "v1", 0, 100, 0, TPF25),
        clip(a(0), "a1", 0, 100, 0, TPF25),
    ];
    let tracks = vec![
        config(v(0), "Main", false, TrackMode::Follow),
        config(a(0), "Dialogue", false, TrackMode::Analyse),
    ];
    let removals: Vec<TickRange> = (0..5)
        .map(|index| TickRange {
            start: frames(5 + index * 15, TPF25),
            end: frames(8 + index * 15, TPF25),
        })
        .collect();
    let mut plan_input = input(clips, tracks, removals);
    plan_input.batch_range_limit = 2;
    let plan = plan_cut(&plan_input).expect("plan");
    assert_eq!(plan.batches.len(), 3);
    let mut total_moves = 0;
    for (index, batch) in plan.batches.iter().enumerate() {
        let moves: Vec<(u64, u64)> = batch
            .operations
            .iter()
            .filter_map(|operation| match operation {
                CutOperation::Move {
                    track,
                    from_start,
                    from_end,
                    ..
                } if *track == v(0) => Some((from_start.0, from_end.0)),
                _ => None,
            })
            .collect();
        assert!(!moves.is_empty(), "moves join batch {index} once bounded");
        assert!(
            moves.windows(2).all(|pair| pair[0].0 < pair[1].0),
            "moves are left-to-right: {moves:?}"
        );
        total_moves += batch
            .operations
            .iter()
            .filter(|operation| matches!(operation, CutOperation::Move { .. }))
            .count();
        for expectation in &batch.expected_before {
            assert!(expectation.clip_count > 0);
        }
    }
    assert_eq!(total_moves, 10);
}
