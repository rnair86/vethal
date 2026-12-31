use std::path::Path;
use std::sync::Barrier;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use super::fixtures::{
    ATOMIC_REL, ATOMIC_SHAPE, ContractDir, SetFlagOnDrop, fixture_file, fixture_infos,
    fixture_pieces, infos, is_empty_name_result, make_file_record, make_piece_input, scope_for,
};
use super::observation::{check_cycle, require_non_decreasing, require_present};
use crate::domain::{MatchTier, Piece, Scope};
use crate::store::IndexStore;

pub fn assert_atomic_replace_and_remove<S, F>(open: F, temp_root: &Path)
where
    S: IndexStore,
    F: Fn(&Path) -> S,
{
    assert_basic_lifecycle(&open, temp_root);
    assert_edit_sequence_matches_fresh(&open, temp_root);
    assert_changed_piece_update(&open, temp_root);
    assert_concurrent_replace(&open, temp_root);
    assert_concurrent_remove(&open, temp_root);
}

fn assert_basic_lifecycle<S, F>(open: &F, temp_root: &Path)
where
    S: IndexStore,
    F: Fn(&Path) -> S,
{
    let dir = ContractDir::new(temp_root, "basic-lifecycle");
    let z_rel = "src/z.rs";
    let a_rel = "src/a.rs";
    let z_file = fixture_file(z_rel, 0);
    let a_file = fixture_file(a_rel, 0);
    {
        let store = open(dir.path());
        store
            .replace_file(&z_file, &fixture_pieces(z_rel, 0, ATOMIC_SHAPE))
            .expect("seed z");
        store
            .replace_file(&a_file, &fixture_pieces(a_rel, 0, ATOMIC_SHAPE))
            .expect("seed a");
        assert_eq!(store.file("missing.rs").expect("read missing file"), None);
        assert!(
            store
                .outline("missing.rs")
                .expect("read missing outline")
                .is_empty()
        );
        assert_eq!(
            store.all_files().expect("list files"),
            vec![a_file.clone(), z_file.clone()],
            "all_files must be sorted by relative path"
        );
        assert_eq!(store.file(a_rel).expect("read a"), Some(a_file.clone()));
        assert_eq!(
            store.outline(a_rel).expect("read a outline"),
            fixture_infos(a_rel, 0, ATOMIC_SHAPE)
        );

        let updated = fixture_file(a_rel, 1);
        store
            .replace_file(&updated, &fixture_pieces(a_rel, 1, ATOMIC_SHAPE))
            .expect("replace a");
        assert_eq!(
            store.file(a_rel).expect("read updated a"),
            Some(updated.clone())
        );
        assert_eq!(
            store.outline(a_rel).expect("read updated outline"),
            fixture_infos(a_rel, 1, ATOMIC_SHAPE)
        );

        let empty_file = fixture_file(a_rel, 2);
        store
            .replace_file(&empty_file, &[])
            .expect("replace a with no pieces");
        assert_eq!(
            store.file(a_rel).expect("read empty-pieces file"),
            Some(empty_file)
        );
        assert!(
            store
                .outline(a_rel)
                .expect("read empty-pieces outline")
                .is_empty()
        );

        store
            .replace_file(&updated, &fixture_pieces(a_rel, 1, ATOMIC_SHAPE))
            .expect("restore a");
        store.remove_file(a_rel).expect("remove a");
        assert_eq!(store.file(a_rel).expect("read removed a"), None);
        assert!(
            store
                .outline(a_rel)
                .expect("read removed outline")
                .is_empty()
        );
        assert!(
            store
                .search_words(&["sharedword".to_string()], &scope_for(a_rel), 10)
                .expect("search removed a")
                .is_empty()
        );
        assert_eq!(
            store.all_files().expect("list files after remove"),
            vec![z_file.clone()]
        );
        store
            .remove_file("missing.rs")
            .expect("removing a missing path is a no-op");
    }
    let reopened = open(dir.path());
    assert_eq!(
        reopened.file(z_rel).expect("read reopened file"),
        Some(z_file)
    );
    assert_eq!(
        reopened.outline(z_rel).expect("read reopened outline"),
        fixture_infos(z_rel, 0, ATOMIC_SHAPE)
    );
}

fn assert_edit_sequence_matches_fresh<S, F>(open: &F, temp_root: &Path)
where
    S: IndexStore,
    F: Fn(&Path) -> S,
{
    let edited_dir = ContractDir::new(temp_root, "sequence-edited");
    let fresh_dir = ContractDir::new(temp_root, "sequence-fresh");
    let edited = open(edited_dir.path());
    let fresh = open(fresh_dir.path());
    let one_rel = "src/one.rs";
    let two_rel = "src/two.rs";
    let moved_two_rel = "src/moved/two.rs";
    let old_rel = "src/old.rs";

    for (rel, generation) in [(one_rel, 0), (two_rel, 0), (old_rel, 0)] {
        edited
            .replace_file(
                &fixture_file(rel, generation),
                &fixture_pieces(rel, generation, ATOMIC_SHAPE),
            )
            .expect("seed edited index");
    }
    edited
        .replace_file(
            &fixture_file(one_rel, 1),
            &fixture_pieces(one_rel, 1, ATOMIC_SHAPE),
        )
        .expect("edit one");
    edited.remove_file(two_rel).expect("remove moved source");
    edited
        .replace_file(
            &fixture_file(moved_two_rel, 1),
            &fixture_pieces(moved_two_rel, 1, ATOMIC_SHAPE),
        )
        .expect("insert moved file");
    edited.remove_file(old_rel).expect("delete old file");
    edited
        .replace_file(
            &fixture_file(one_rel, 2),
            &fixture_pieces(one_rel, 2, ATOMIC_SHAPE),
        )
        .expect("replace one finally");

    fresh
        .replace_file(
            &fixture_file(one_rel, 2),
            &fixture_pieces(one_rel, 2, ATOMIC_SHAPE),
        )
        .expect("seed fresh one");
    fresh
        .replace_file(
            &fixture_file(moved_two_rel, 1),
            &fixture_pieces(moved_two_rel, 1, ATOMIC_SHAPE),
        )
        .expect("seed fresh moved file");

    assert_eq!(
        edited.all_files().expect("edited files"),
        fresh.all_files().expect("fresh files"),
        "edited index files must match a fresh index"
    );
    for rel in [one_rel, moved_two_rel] {
        assert_eq!(
            edited.outline(rel).expect("edited outline"),
            fresh.outline(rel).expect("fresh outline"),
            "outline differs from fresh index for {rel}"
        );
    }
    for rel in [two_rel, old_rel] {
        assert_eq!(edited.file(rel).expect("removed file lookup"), None);
        assert!(edited.outline(rel).expect("removed outline").is_empty());
    }
}

fn assert_changed_piece_update<S, F>(open: &F, temp_root: &Path)
where
    S: IndexStore,
    F: Fn(&Path) -> S,
{
    let dir = ContractDir::new(temp_root, "changed-piece");
    let rel = "src/changed.rs";
    let initial_file = make_file_record(rel, "changed-v1", 10);
    let initial_pieces = vec![
        make_piece_input(
            rel,
            Some("changed::alpha"),
            1,
            3,
            "fn alpha() {\n    sharedword();\n}\n".to_string(),
            "changed alpha fn sharedword".to_string(),
        ),
        make_piece_input(
            rel,
            Some("changed::beta"),
            5,
            7,
            "fn beta() {\n    sharedword();\n}\n".to_string(),
            "changed beta fn sharedword".to_string(),
        ),
        make_piece_input(
            rel,
            Some("changed::gamma"),
            9,
            11,
            "fn gamma() {\n    sharedword();\n}\n".to_string(),
            "changed gamma fn sharedword".to_string(),
        ),
    ];
    let updated_file = make_file_record(rel, "changed-v2", 20);
    let updated_pieces = vec![
        make_piece_input(
            rel,
            Some("changed::alpha"),
            1,
            4,
            "fn alpha() {\n    sharedword();\n    extra();\n}\n".to_string(),
            "changed alpha fn sharedword extra".to_string(),
        ),
        make_piece_input(
            rel,
            Some("changed::beta"),
            8,
            10,
            "fn beta() {\n    sharedword();\n}\n".to_string(),
            "changed beta fn sharedword".to_string(),
        ),
    ];

    let store = open(dir.path());
    store
        .replace_file(&initial_file, &initial_pieces)
        .expect("seed changed-piece file");
    store
        .replace_file(&updated_file, &updated_pieces)
        .expect("replace file with one changed, one shifted unchanged, one dropped piece");
    assert_eq!(
        store.file(rel).expect("read changed file"),
        Some(updated_file)
    );
    assert_eq!(
        store.outline(rel).expect("read changed outline"),
        infos(&updated_pieces),
        "outline must reflect line shifts of unchanged pieces"
    );

    let scope = scope_for(rel);
    let alpha = store
        .find_name("changed::alpha", &scope, 5, 5)
        .expect("find edited alpha");
    assert_eq!(alpha.tier, MatchTier::ExactFull);
    assert_eq!(alpha.total_matches, 1);
    assert_eq!(alpha.top_pieces.len(), 1);
    assert_eq!(alpha.top_pieces[0].info, updated_pieces[0].info);
    assert_eq!(alpha.top_pieces[0].code, updated_pieces[0].code);

    let beta = store
        .find_name("changed::beta", &scope, 5, 5)
        .expect("find shifted beta");
    assert_eq!(beta.tier, MatchTier::ExactFull);
    assert_eq!(beta.total_matches, 1);
    assert_eq!(beta.top_pieces.len(), 1);
    assert_eq!(
        beta.top_pieces[0].info, updated_pieces[1].info,
        "name search must return shifted line numbers for an unchanged piece"
    );
    assert_eq!(beta.top_pieces[0].code, updated_pieces[1].code);

    let gamma = store
        .find_name("changed::gamma", &scope, 5, 5)
        .expect("find dropped gamma");
    assert!(is_empty_name_result(&gamma));

    let words = store
        .search_words(
            &["sharedword".to_string()],
            &scope,
            updated_pieces.len() + 1,
        )
        .expect("search changed pieces");
    let mut observed: Vec<Piece> = words;
    let mut expected: Vec<Piece> = updated_pieces
        .iter()
        .map(|piece| Piece {
            info: piece.info.clone(),
            code: piece.code.clone(),
        })
        .collect();
    let sort_key = |left: &Piece, right: &Piece| {
        left.info
            .start_line
            .cmp(&right.info.start_line)
            .then_with(|| left.info.end_line.cmp(&right.info.end_line))
            .then_with(|| left.info.symbol_name.cmp(&right.info.symbol_name))
    };
    observed.sort_by(sort_key);
    expected.sort_by(sort_key);
    assert_eq!(
        observed, expected,
        "word search must return shifted metadata for unchanged pieces and omit dropped pieces"
    );
}

fn assert_concurrent_replace<S, F>(open: &F, temp_root: &Path)
where
    S: IndexStore,
    F: Fn(&Path) -> S,
{
    let dir = ContractDir::new(temp_root, "atomic-replace");
    let rel = ATOMIC_REL;
    let shape = ATOMIC_SHAPE;
    let seed_store = open(dir.path());
    seed_store
        .replace_file(&fixture_file(rel, 0), &fixture_pieces(rel, 0, shape))
        .expect("seed atomic replace fixture");
    drop(seed_store);

    let reader_count = 3usize;
    let min_generations = 10u64;
    let min_observations = 60usize;
    let writer_done = AtomicBool::new(false);
    let reader_stopped = AtomicBool::new(false);
    let observations = AtomicUsize::new(0);
    let barrier = Barrier::new(reader_count + 1);
    let writer_store = open(dir.path());
    let reader_stores: Vec<S> = (0..reader_count).map(|_| open(dir.path())).collect();
    let mut last_written_generation = 0u64;

    thread::scope(|scope| {
        let _done_guard = SetFlagOnDrop(&writer_done);
        let mut handles = Vec::new();
        for (reader_id, store) in reader_stores.into_iter().enumerate() {
            let barrier_ref = &barrier;
            let writer_done_ref = &writer_done;
            let reader_stopped_ref = &reader_stopped;
            let observations_ref = &observations;
            handles.push(scope.spawn(move || {
                let _stopped_guard = SetFlagOnDrop(reader_stopped_ref);
                barrier_ref.wait();
                let mut cycles = 0usize;
                let mut previous = None;
                let mut first_seen = None;
                let mut saw_generation_change = false;
                while !writer_done_ref.load(Ordering::Acquire) {
                    let observation = check_cycle(&store, rel, shape).unwrap_or_else(|error| {
                        panic!("atomic replace reader {reader_id} cycle {cycles}: {error}")
                    });
                    let context = format!("atomic replace reader {reader_id} cycle {cycles}");
                    require_present(observation, &context)
                        .unwrap_or_else(|error| panic!("{error}"));
                    if let Some(previous) = previous {
                        require_non_decreasing(previous, observation, &context)
                            .unwrap_or_else(|error| panic!("{error}"));
                    }
                    for (_, generation) in observation.reads() {
                        if let Some(generation) = generation {
                            match first_seen {
                                Some(first) if first != generation => saw_generation_change = true,
                                None => first_seen = Some(generation),
                                _ => {}
                            }
                        }
                    }
                    previous = Some(observation);
                    cycles += 1;
                    observations_ref.fetch_add(1, Ordering::Relaxed);
                    thread::yield_now();
                }
                let final_observation =
                    check_cycle(&store, rel, shape).unwrap_or_else(|error| {
                        panic!("atomic replace reader {reader_id} final observation: {error}")
                    });
                assert!(
                    final_observation.at_rest_generation().is_some(),
                    "atomic replace reader {reader_id} final observation is not a stable generation: {final_observation:?}"
                );
                assert!(
                    cycles > 0,
                    "atomic replace reader {reader_id} completed zero concurrent checks"
                );
                saw_generation_change
            }));
        }

        barrier.wait();
        let deadline = Instant::now() + Duration::from_secs(15);
        let mut generation = 1u64;
        loop {
            assert!(
                !reader_stopped.load(Ordering::Acquire),
                "atomic replace reader stopped unexpectedly while writer was active"
            );
            writer_store
                .replace_file(
                    &fixture_file(rel, generation),
                    &fixture_pieces(rel, generation, shape),
                )
                .expect("atomic replace");
            last_written_generation = generation;
            generation += 1;
            if generation > min_generations
                && observations.load(Ordering::Acquire) >= min_observations
            {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "timed out waiting for atomic replace readers to observe concurrent states"
            );
            thread::yield_now();
        }
        writer_done.store(true, Ordering::Release);
        let mut any_reader_saw_change = false;
        for handle in handles {
            any_reader_saw_change |= handle
                .join()
                .expect("atomic replace reader thread panicked");
        }
        assert!(
            any_reader_saw_change,
            "no atomic replace reader observed a generation change"
        );
        assert!(
            observations.load(Ordering::Acquire) >= min_observations,
            "writer stopped before readers observed enough replacement states"
        );
    });

    drop(writer_store);
    let store = open(dir.path());
    let final_observation =
        check_cycle(&store, rel, shape).expect("final atomic replacement observation");
    assert_eq!(
        final_observation.at_rest_generation(),
        Some(last_written_generation),
        "final atomic replacement state must equal the last written generation"
    );
}

fn assert_concurrent_remove<S, F>(open: &F, temp_root: &Path)
where
    S: IndexStore,
    F: Fn(&Path) -> S,
{
    let dir = ContractDir::new(temp_root, "atomic-remove");
    let rel = ATOMIC_REL;
    let shape = ATOMIC_SHAPE;
    let seed_store = open(dir.path());
    seed_store
        .replace_file(&fixture_file(rel, 0), &fixture_pieces(rel, 0, shape))
        .expect("seed atomic remove fixture");
    drop(seed_store);

    let reader_count = 3usize;
    let required_post_remove_cycles = 3usize;
    let writer_done = AtomicBool::new(false);
    let reader_stopped = AtomicBool::new(false);
    let remove_completed = AtomicBool::new(false);
    let observed_once: Vec<AtomicBool> =
        (0..reader_count).map(|_| AtomicBool::new(false)).collect();
    let post_remove_cycles: Vec<AtomicUsize> =
        (0..reader_count).map(|_| AtomicUsize::new(0)).collect();
    let barrier = Barrier::new(reader_count + 1);
    let writer_store = open(dir.path());
    let reader_stores: Vec<S> = (0..reader_count).map(|_| open(dir.path())).collect();

    thread::scope(|scope| {
        let _done_guard = SetFlagOnDrop(&writer_done);
        let mut handles = Vec::new();
        for (reader_id, store) in reader_stores.into_iter().enumerate() {
            let barrier_ref = &barrier;
            let writer_done_ref = &writer_done;
            let reader_stopped_ref = &reader_stopped;
            let remove_completed_ref = &remove_completed;
            let observed_once_ref = &observed_once;
            let post_remove_cycles_ref = &post_remove_cycles;
            handles.push(scope.spawn(move || {
                let _stopped_guard = SetFlagOnDrop(reader_stopped_ref);
                barrier_ref.wait();
                let mut cycles = 0usize;
                let mut saw_absent = false;
                let mut post_remove_count = 0usize;
                while !writer_done_ref.load(Ordering::Acquire) {
                    let after_remove = remove_completed_ref.load(Ordering::Acquire);
                    let observation = check_cycle(&store, rel, shape).unwrap_or_else(|error| {
                        panic!("atomic remove reader {reader_id} cycle {cycles}: {error}")
                    });
                    if saw_absent && !observation.is_absent() {
                        panic!(
                            "atomic remove reader {reader_id} observed data after absence in cycle {cycles}: {observation:?}"
                        );
                    }
                    if after_remove {
                        assert!(
                            observation.is_absent(),
                            "atomic remove reader {reader_id} observed data after remove completed in cycle {cycles}: {observation:?}"
                        );
                        post_remove_count += 1;
                        post_remove_cycles_ref[reader_id]
                            .store(post_remove_count, Ordering::Release);
                    }
                    saw_absent |= observation.has_any_absent();
                    observed_once_ref[reader_id].store(true, Ordering::Release);
                    cycles += 1;
                    thread::yield_now();
                }
                let final_observation =
                    check_cycle(&store, rel, shape).unwrap_or_else(|error| {
                        panic!("atomic remove reader {reader_id} final observation: {error}")
                    });
                assert!(
                    final_observation.is_absent(),
                    "atomic remove reader {reader_id} observed non-absent state after remove: {final_observation:?}"
                );
                assert!(
                    cycles > 0,
                    "atomic remove reader {reader_id} completed zero concurrent checks"
                );
                assert!(
                    post_remove_count >= required_post_remove_cycles,
                    "atomic remove reader {reader_id} completed only {post_remove_count} post-remove cycles"
                );
            }));
        }

        barrier.wait();
        let deadline = Instant::now() + Duration::from_secs(15);
        while !observed_once
            .iter()
            .all(|flag| flag.load(Ordering::Acquire))
        {
            assert!(
                !reader_stopped.load(Ordering::Acquire),
                "atomic remove reader stopped before remove"
            );
            assert!(
                Instant::now() < deadline,
                "timed out waiting for atomic remove readers"
            );
            thread::yield_now();
        }
        writer_store.remove_file(rel).expect("atomic remove");
        remove_completed.store(true, Ordering::Release);
        while !post_remove_cycles
            .iter()
            .all(|cycles| cycles.load(Ordering::Acquire) >= required_post_remove_cycles)
        {
            assert!(
                !reader_stopped.load(Ordering::Acquire),
                "atomic remove reader stopped during post-remove checks"
            );
            assert!(
                Instant::now() < deadline,
                "timed out waiting for readers to verify removal"
            );
            thread::sleep(Duration::from_millis(1));
        }
        writer_done.store(true, Ordering::Release);
        for handle in handles {
            handle.join().expect("atomic remove reader thread panicked");
        }
    });

    drop(writer_store);
    let store = open(dir.path());
    let final_observation =
        check_cycle(&store, rel, shape).expect("final atomic remove observation");
    assert!(
        final_observation.is_absent(),
        "file must be absent after atomic remove: {final_observation:?}"
    );
    assert!(
        store
            .all_files()
            .expect("all_files after atomic remove")
            .is_empty()
    );
    assert!(
        store
            .search_words(&["sharedword".to_string()], &Scope::default(), 10)
            .expect("unscoped search after atomic remove")
            .is_empty()
    );
}
