// Tests for the release review of 23 Dec 2026: what an earlier action may still do once the operator
// has moved on, sounds that are too short or silent to measure, and backups. The numbers in the
// headings are the review's.
mod common;
use common::*;

use std::path::{Path, PathBuf};

use cueplay_engine::kira::backend::mock::MockBackend;
use cueplay_engine::show::{self, Cue, Exclusive, Follow, Pad, Show};
use cueplay_engine::{analysis, Engine, GoResult};

type Mock = Engine<MockBackend>;

/// Cues a (1.6 s), b (4 s) and c (1 s) in a loaded engine; `change` sets them up first.
fn abc(dir: &Path, change: impl Fn(&mut [Cue])) -> (Mock, Show, [String; 3]) {
    let mut cues = vec![cue(dir, "a", 1.6), cue(dir, "b", 4.0), cue(dir, "c", 1.0)];
    change(&mut cues);
    let ids = [cues[0].id.clone(), cues[1].id.clone(), cues[2].id.clone()];
    let (s, base) = show_with(dir, cues);
    let mut e = engine();
    e.set_show(s.clone(), Some(base));
    (e, s, ids)
}

fn playing(e: &Mock, id: &str) -> usize {
    e.running().iter().filter(|r| r.cue_id == id && !r.stopping).count()
}

fn folder() -> tempfile::TempDir {
    tempfile::tempdir().unwrap()
}

// ---- 2: a follow happens once, and never after the operator moved on ----

#[test]
fn a_follow_at_the_end_does_not_play_a_second_copy_after_an_early_go() {
    let d = folder();
    let (mut e, _, [_, b, _]) = abc(d.path(), |c| c[0].follow = Follow::AfterEnd);
    e.go();
    run(&mut e, 0.8);
    e.go();
    run(&mut e, 1.3);
    assert_eq!(playing(&e, &b), 1);
}

#[test]
fn a_timed_follow_does_not_play_a_second_copy_or_rewind_the_show() {
    let d = folder();
    let (mut e, _, [_, b, c]) = abc(d.path(), |c| c[0].follow = Follow::AfterStart { delay: 1.5 });
    e.go();
    run(&mut e, 0.5);
    assert_eq!(e.state().pending.len(), 1);
    e.go();
    assert!(e.state().pending.is_empty(), "no countdown to something that won't happen");
    run(&mut e, 0.6);
    e.go();
    run(&mut e, 0.6);
    assert_eq!(e.playhead(), None, "a, b and c were fired");
    assert_eq!((playing(&e, &b), playing(&e, &c)), (1, 1));
}

#[test]
fn an_early_go_during_a_pre_wait_uses_up_the_follow_too() {
    let d = folder();
    let (mut e, _, [_, b, _]) = abc(d.path(), |c| {
        c[0].follow = Follow::AfterStart { delay: 1.0 };
        c[1].pre_wait = 0.5;
    });
    e.go();
    run(&mut e, 0.9);
    e.go(); // b now waits 0.5 s; the follow would have been due after 0.1 s
    run(&mut e, 1.2);
    assert_eq!(playing(&e, &b), 1);
}

#[test]
fn skipping_past_the_next_cue_cancels_the_follow() {
    for follow in [Follow::AfterEnd, Follow::AfterStart { delay: 1.0 }] {
        let d = folder();
        let (mut e, _, [_, _, c]) = abc(d.path(), |cues| cues[0].follow = follow);
        e.go();
        run(&mut e, 0.5);
        e.set_playhead(Some(c.clone()));
        assert!(e.state().pending.is_empty());
        run(&mut e, 1.6);
        assert!(!e.is_playing(), "nothing starts by itself any more ({follow:?})");
        assert_eq!(e.playhead(), Some(c.as_str()));
    }
}

#[test]
fn make_next_gives_the_follow_a_new_target() {
    let d = folder();
    let (mut e, mut s, [_, b, c]) = abc(d.path(), |c| c[0].follow = Follow::AfterStart { delay: 1.0 });
    e.go();
    run(&mut e, 0.5);
    // What Make next does: move c in front of b, then stand c by.
    s.move_before(&c, &b);
    e.set_show(s, Some(d.path().into()));
    e.set_playhead(Some(c.clone()));
    run(&mut e, 0.8);
    assert_eq!((playing(&e, &b), playing(&e, &c)), (0, 1));
}

#[test]
fn stopping_a_cue_cancels_its_timed_follow_but_its_own_end_does_not() {
    let d = folder();
    let (mut e, _, [a, b, _]) = abc(d.path(), |c| {
        c[0].follow = Follow::AfterStart { delay: 2.0 };
        c[0].stop_fade = 0.0;
    });
    e.go();
    run(&mut e, 0.5);
    e.stop_cue(&a);
    run(&mut e, 2.0);
    assert_eq!(playing(&e, &b), 0, "stopped by the operator");

    e.set_playhead(Some(a));
    e.go();
    run(&mut e, 2.3); // a itself lasts only 1.6 s
    assert_eq!(playing(&e, &b), 1, "ended by itself");
}

#[test]
fn playing_a_cue_again_on_purpose_still_follows_once() {
    let d = folder();
    let (mut e, _, [a, b, _]) = abc(d.path(), |c| c[0].follow = Follow::AfterEnd);
    e.go();
    run(&mut e, 0.8);
    e.set_playhead(Some(a.clone()));
    e.go();
    run(&mut e, 0.2);
    assert_eq!(playing(&e, &a), 2);
    run(&mut e, 0.9); // the first a has ended, the second hasn't
    assert_eq!((playing(&e, &a), playing(&e, &b)), (1, 0));
    run(&mut e, 0.8);
    assert_eq!((playing(&e, &a), playing(&e, &b)), (0, 1));
}

#[test]
fn a_missing_file_does_not_pull_the_show_on_after_the_operator_moved() {
    let d = folder();
    let (mut e, _, [_, b, _]) = abc(d.path(), |c| {
        c[0].file = d.path().join("gone.wav").to_string_lossy().to_string();
        c[0].follow = Follow::AfterEnd;
    });
    e.go();
    e.go(); // b, before the loader reported a's file
    run(&mut e, 0.3);
    assert_eq!(playing(&e, &b), 1);
}

// ---- 6: the end of the show stays the end ----

#[test]
fn moving_the_master_fader_after_the_last_cue_does_not_restart_the_show() {
    for cues in [1, 3] {
        let d = folder();
        let (mut e, mut s, ids) = abc(d.path(), |_| {});
        s.sections[0].cues.truncate(cues);
        e.set_show(s.clone(), Some(d.path().into()));
        for _ in 0..cues {
            assert_eq!(e.go(), GoResult::Fired);
        }
        s.settings.master_db = -4.0;
        e.set_show(s.clone(), Some(d.path().into()));
        assert_eq!(e.playhead(), None);
        assert_eq!(e.go(), GoResult::EndOfShow);
        // Picking a cue makes it playable again, and so does opening another show.
        e.set_playhead(Some(ids[0].clone()));
        assert_eq!(e.go(), GoResult::Fired);
        let (_, other, new) = abc(d.path(), |_| {});
        e.set_show(other, Some(d.path().into()));
        assert_eq!(e.playhead(), Some(new[0].as_str()));
    }
}

#[test]
fn a_new_output_keeps_the_end_of_the_show() {
    let d = folder();
    let (_, s, _) = abc(d.path(), |_| {});
    let mut fresh = engine();
    fresh.set_show(s.clone(), Some(d.path().into()));
    fresh.set_playhead(None); // what the desktop app does when the old engine was at the end
    fresh.set_show(s, Some(d.path().into()));
    assert_eq!(fresh.go(), GoResult::EndOfShow);
}

#[test]
fn deleting_the_standby_cue_stands_the_next_one_by() {
    let d = folder();
    let (mut e, mut s, [_, _, c]) = abc(d.path(), |_| {});
    e.go();
    s.sections[0].cues.remove(1);
    e.set_show(s, Some(d.path().into()));
    assert_eq!(e.playhead(), Some(c.as_str()));
}

// ---- 10: pause and "stop the others" while files are still opening ----

#[test]
fn a_cue_whose_file_opens_during_a_pause_waits_for_resume() {
    let d = folder();
    let (mut e, _, [a, ..]) = abc(d.path(), |_| {});
    e.go();
    assert!(e.is_loading());
    e.toggle_pause_all();
    run(&mut e, 0.8);
    assert!(e.is_paused() && e.running().is_empty());
    assert!(e.is_playing(), "not idle: switching the output now would lose the cue");
    e.toggle_pause_all();
    run(&mut e, 0.3);
    assert_eq!(playing(&e, &a), 1);
    assert!(e.running()[0].position < 0.35, "from the top");
}

#[test]
fn panic_during_a_pause_forgets_the_cue_that_was_still_opening() {
    let d = folder();
    let (mut e, ..) = abc(d.path(), |c| c[0].follow = Follow::AfterEnd);
    e.go();
    e.toggle_pause_all();
    run(&mut e, 0.2);
    e.panic();
    run(&mut e, 0.5);
    assert!(!e.is_playing() && !e.is_loading() && !e.is_paused());
}

#[test]
fn go_while_paused_resumes_even_at_the_end_of_the_show() {
    let d = folder();
    let (mut e, _, [_, b, c]) = abc(d.path(), |_| {});
    e.set_playhead(Some(b.clone()));
    e.go();
    run(&mut e, 0.2);
    e.toggle_pause_all();
    assert_eq!(e.go(), GoResult::Fired, "resumes and plays c");
    run(&mut e, 0.2);
    assert_eq!((e.is_paused(), playing(&e, &c)), (false, 1));
    e.toggle_pause_all();
    assert_eq!(e.go(), GoResult::Fired, "nothing left to play, but it does resume");
    assert!(!e.is_paused());
    assert_eq!(e.go(), GoResult::EndOfShow);
}

#[test]
fn an_exclusive_cue_also_stops_a_cue_that_was_still_opening() {
    let d = folder();
    let (mut e, _, [a, b, _]) = abc(d.path(), |c| c[1].exclusive = Exclusive::Stop);
    e.go();
    assert!(e.is_loading());
    e.go();
    run(&mut e, 0.4);
    assert_eq!((playing(&e, &a), playing(&e, &b)), (0, 1));
}

#[test]
fn an_exclusive_cue_stops_the_others_when_it_starts_not_at_go() {
    let d = folder();
    let (mut e, _, [a, b, _]) = abc(d.path(), |c| {
        c[1].exclusive = Exclusive::Stop;
        c[1].pre_wait = 0.8;
    });
    e.go();
    run(&mut e, 0.4);
    e.go();
    run(&mut e, 0.6);
    assert_eq!(playing(&e, &a), 1, "still plays during the pre-wait");
    run(&mut e, 0.4);
    assert_eq!((playing(&e, &a), playing(&e, &b)), (0, 1));
}

#[test]
fn an_exclusive_cue_without_a_file_leaves_the_music_on() {
    let d = folder();
    let (mut e, _, [a, ..]) = abc(d.path(), |c| {
        c[1].exclusive = Exclusive::Stop;
        c[1].file = d.path().join("gone.wav").to_string_lossy().to_string();
    });
    e.go();
    run(&mut e, 0.2);
    e.go();
    run(&mut e, 0.4);
    assert_eq!(playing(&e, &a), 1);
}

#[test]
fn an_exclusive_cue_leaves_what_was_started_after_it() {
    let d = folder();
    let (mut e, _, [a, b, c]) = abc(d.path(), |cues| {
        cues[1].exclusive = Exclusive::Stop;
        cues[1].pre_wait = 0.5;
    });
    e.go();
    run(&mut e, 0.2);
    e.go();
    e.go(); // c, during b's pre-wait
    run(&mut e, 0.7);
    assert_eq!((playing(&e, &a), playing(&e, &b), playing(&e, &c)), (0, 1, 1));
}

// ---- 11: short sounds that play a counted number of times ----

#[test]
fn short_repeats_play_exactly_as_often_as_asked() {
    // Side by side: each has its own engine and mostly waits.
    std::thread::scope(|threads| {
        for ms in [40u32, 50, 100, 340, 500] {
            for count in [1u32, 3, 5] {
                threads.spawn(move || {
                    let d = folder();
                    let mut a = cue(d.path(), "tiny", ms as f32 / 1000.0);
                    a.play_count = count;
                    a.follow = Follow::AfterEnd;
                    let b = cue(d.path(), "next", 3.0);
                    let (s, base) = show_with(d.path(), vec![a.clone(), b.clone()]);
                    let mut e = engine();
                    e.set_show(s, Some(base));
                    run(&mut e, 0.05);
                    e.go();
                    let mut lasted = 0.0;
                    let mut last_pass = 0;
                    while playing(&e, &b.id) == 0 && lasted < 4.0 {
                        run(&mut e, 0.01);
                        lasted += 0.01;
                        last_pass = e.running().iter().find(|r| r.cue_id == a.id).map_or(last_pass, |r| r.pass);
                    }
                    let expected = f64::from(ms * count) / 1000.0;
                    assert!((lasted - expected).abs() < 0.1, "{ms} ms × {count}: next cue after {lasted:.2} s");
                    assert_eq!(last_pass, count);
                });
            }
        }
    });
}

#[test]
fn a_short_part_of_a_longer_file_repeats_with_its_fade_out() {
    let d = folder();
    let mut a = cue(d.path(), "long", 12.0);
    (a.trim_in, a.trim_out, a.play_count, a.fade_out) = (11.0, Some(11.2), 3, 0.1);
    let (s, base) = show_with(d.path(), vec![a]);
    let mut e = engine();
    e.set_show(s, Some(base));
    run(&mut e, 0.05);
    e.go();
    run(&mut e, 0.3);
    let r = &e.running()[0];
    assert_eq!((r.pass, r.stopping), (2, false));
    assert!(r.position < 0.2 && (r.length - 0.2).abs() < 0.001 && r.remaining < 0.4);
    run(&mut e, 0.4);
    assert!(e.running().is_empty());
}

#[test]
fn a_short_loop_keeps_going_until_stopped() {
    let d = folder();
    let mut a = cue(d.path(), "tiny", 0.04);
    a.play_count = 0;
    let (s, base) = show_with(d.path(), vec![a]);
    let mut e = engine();
    e.set_show(s, Some(base));
    e.go();
    run(&mut e, 1.5);
    assert_eq!(e.running().len(), 1);
    e.panic();
    run(&mut e, 0.2);
    assert!(e.running().is_empty());
}

// ---- 5: silent and very short files ----

#[test]
fn silent_and_very_short_sounds_can_be_saved_opened_and_played() {
    let d = folder();
    for (name, secs, amp, known) in
        [("silent", 1.0, 0.0, (false, false)), ("dot", 0.04, 0.3, (false, true)), ("ding", 0.2, 0.3, (false, true)), ("normal", 1.0, 0.3, (true, true))]
    {
        let p = d.path().join(format!("{name}.wav"));
        write_sine(&p, secs, amp, 48_000);
        let l = analysis::analyze(&p).unwrap().loudness;
        assert_eq!((l.lufs.is_some(), l.true_peak_db.is_some()), known, "{name}");
        assert!((l.duration - f64::from(secs)).abs() < 0.001);

        let mut c = Cue::from_file(&p);
        c.loudness = Some(l);
        let pad = Pad { hotkey: "1".into(), cue: Cue { id: "pad".into(), ..c.clone() }, ..Default::default() };
        let (mut s, _) = show_with(d.path(), vec![c.clone()]);
        s.pads.push(pad);
        assert_eq!(c.level_db(&s.settings) == 0.0, l.lufs.is_none(), "no gain without a measurement");
        let file = d.path().join("show.sg");
        show::save(&file, &mut s, None).unwrap();
        let back = show::load(&file).unwrap();
        let (was, now) = (&s.sections[0].cues[0], &back.sections[0].cues[0]);
        assert_eq!((&now.file, now.loudness.unwrap().lufs), (&was.file, was.loudness.unwrap().lufs));

        let mut e = engine();
        e.set_show(back, Some(d.path().into()));
        e.go();
        e.play_pad(&s.pads[0].id);
        run(&mut e, 0.02);
        assert_eq!(e.running().len(), 2, "{name} plays as a cue and as a pad");
    }
}

#[test]
fn a_show_saved_with_nulls_by_an_older_version_opens() {
    let d = folder();
    let file = d.path().join("old.sg");
    std::fs::write(&file, r#"{"sections":[{"cues":[{"name":"x","loudness":{"lufs":null,"truePeakDb":null,"lra":0,"duration":1.5}}]}]}"#).unwrap();
    let l = show::load(&file).unwrap().sections[0].cues[0].loudness.unwrap();
    assert_eq!((l.lufs, l.true_peak_db, l.duration), (None, None, 1.5));
}

// ---- 4: backups ----

#[test]
fn backups_are_per_show_and_leave_other_files_alone() {
    let d = folder();
    let list = |start: &str| -> Vec<PathBuf> {
        let mut v: Vec<_> = std::fs::read_dir(d.path().join("backups")).unwrap().flatten().map(|e| e.path()).collect();
        v.retain(|p| p.file_name().unwrap().to_string_lossy().starts_with(start));
        v.sort();
        v
    };
    let song = cue(d.path(), "song", 0.1);
    let (mut a, _) = show_with(d.path(), vec![song.clone()]);
    let (mut b, _) = show_with(d.path(), vec![song]);
    let (pa, pb) = (d.path().join("Feest.sg"), d.path().join("Feest-2.sg"));
    std::fs::create_dir_all(d.path().join("backups")).unwrap();
    // A backup from an older version (seconds), and files that aren't ours.
    std::fs::write(d.path().join("backups/Feest-1700000000.sg"), "{}").unwrap();
    for i in 0..20 {
        std::fs::write(d.path().join(format!("backups/notes{i:02}.txt")), "mine").unwrap();
    }
    for i in 0..26 {
        a.name = format!("save {i}");
        show::save(&pa, &mut a, None).unwrap();
        show::save(&pb, &mut b, None).unwrap();
    }
    assert_eq!(list("notes").len(), 20);
    assert_eq!(list("Feest-2-").len(), 20);
    let own: Vec<_> = list("Feest-").into_iter().filter(|p| !p.to_string_lossy().contains("Feest-2-")).collect();
    assert_eq!(own.len(), 20, "quick saves each keep their own backup");

    // The oldest one left is the 20th-last save, and it finds its sound.
    let oldest = show::load(&own[0]).unwrap();
    assert_eq!(oldest.name, "save 5");
    let sound = oldest.resolve(own[0].parent(), &oldest.sections[0].cues[0].file);
    assert!(sound.exists(), "{}", sound.display());
}
