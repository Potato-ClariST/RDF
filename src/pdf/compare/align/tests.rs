use super::*;
use eframe::egui::Color32;

fn profile(text: &str) -> Profile {
    Profile::new(
        text.into(),
        [256., 256.],
        0,
        &ColorImage::filled([16, 16], Color32::WHITE),
    )
}
fn pair(old: &[&str], new: &[&str]) -> Vec<Link> {
    let build = |pages: &[&str]| pages.iter().map(|&text| profile(text)).collect::<Vec<_>>();
    match_pages(&build(old), &build(new), &Job::default()).unwrap()
}

fn covered(links: &[Link], a: usize, b: usize) {
    for side in 0..2 {
        let mut pages: Vec<_> = links
            .iter()
            .filter_map(|link| [link.id.old, link.id.new][side])
            .collect();
        pages.sort_unstable();
        assert_eq!(pages, (0..[a, b][side]).collect::<Vec<_>>());
    }
    assert!(
        links
            .iter()
            .all(|link| link.id.old.is_some() || link.id.new.is_some())
    );
}

#[test]
fn unordered_pages_right_after_an_insertion_preserve_the_other_anchors() {
    let links = pair(&["A", "B", "C", "D", "E"], &["D", "A", "X", "B", "C", "E"]);
    covered(&links, 5, 6);
    assert_eq!(
        links.iter().map(|l| l.id.old).collect::<Vec<_>>(),
        [Some(3), Some(0), None, Some(1), Some(2), Some(4)]
    );
    assert!(links[0].moved);
    assert!(!links[1..].iter().any(|l| l.moved));
    let reverse = pair(&["X", "A", "B", "Y", "C", "Z"], &["A", "B", "C"]);
    covered(&reverse, 6, 3);
    assert_eq!(reverse.iter().filter(|l| l.id.new.is_none()).count(), 3);
    assert!(!reverse.iter().any(|l| l.moved));
}

#[test]
fn shifted_scan_marks_with_identical_ink_totals_are_separate_anchors() {
    let scan = |x: usize| {
        let mut image = ColorImage::filled([64, 64], Color32::WHITE);
        image[(x, 2)] = Color32::BLACK;
        Profile::new(String::new(), [256., 256.], 0, &image)
    };
    let (a, b) = ([scan(0), scan(1), scan(2)], [scan(2), scan(0), scan(1)]);
    assert_eq!(a[0].ink, a[1].ink);
    let links = match_pages(&a, &b, &Job::default()).unwrap();
    assert_eq!(links[0].id.old, Some(2));
    assert!(links[0].moved);
    assert!(links.iter().all(|l| l.confidence == Confidence::Exact));
}

#[test]
fn exact_pages_repetitions_and_similar_pages_have_distinct_certainty() {
    let exact = pair(&["A", "B", "C"], &["A", "B", "C"]);
    assert!(
        exact
            .iter()
            .all(|l| l.confidence == Confidence::Exact && !l.moved)
    );
    let repeated = pair(&["A", "A", "B"], &["A", "B", "A", "A"]);
    covered(&repeated, 3, 4);
    assert_eq!(
        repeated
            .iter()
            .filter(|l| l.confidence == Confidence::Repeated)
            .count(),
        3
    );
    let near = pair(
        &["月度總結第壹期", "月度總結第貳期"],
        &["月度總結第叁期", "月度總結第肆期"],
    );
    assert!(near.iter().all(|l| l.confidence == Confidence::Review));
    let edited = pair(
        &["Repeated invoice 240", "Repeated invoice 240"],
        &["Repeated invoice 240", "Repeated invoice 245"],
    );
    assert!(edited.iter().all(|l| l.confidence.uncertain()));
    let fallback = pair(&["A", "B", "C"], &["A", "K", "C"]);
    assert_eq!(fallback[1].confidence, Confidence::Review);
    let split = pair(&["A", "B", "C"], &["A", "C", "D"]);
    assert_eq!(split.len(), 4);
    assert_eq!(
        split
            .iter()
            .filter(|l| l.confidence == Confidence::Unpaired)
            .count(),
        2
    );
}

#[test]
fn manual_pairs_swap_detach_rejoin_without_losing_or_reusing_pages() {
    let links = pair(&["A", "A", "B"], &["A", "A", "B"]);
    let result = remap(links, 0, Some(1)).unwrap();
    covered(&result, 3, 3);
    assert_eq!(result[0].id.old, Some(1));
    assert_eq!(result[1].id.old, Some(0));
    assert!(
        result[..2]
            .iter()
            .all(|l| l.confidence == Confidence::Manual)
    );
    let result = remap(result, 0, None).unwrap();
    covered(&result, 3, 3);
    assert_eq!(result.len(), 4);
    let result = remap(result, 2, Some(1)).unwrap();
    covered(&result, 3, 3);
    let result = remap(result, 0, Some(2)).unwrap();
    covered(&result, 3, 3);
    assert_eq!(result.len(), 3);
    assert!(remap(result.clone(), 3, Some(0)).is_err());
    assert!(remap(result, 0, Some(3)).is_err());
}

#[test]
fn global_assignment_and_cancellation() {
    let job = Job::default();
    let cost = vec![vec![-0.90, -0.83], vec![-0.84, -0.02]];
    assert_eq!(assigned(&cost, &job).unwrap(), [1, 0]);
    job.cancel();
    assert!(assigned(&cost, &job).is_err());
    assert!(match_pages(&[profile("A")], &[profile("B")], &job).is_err());
}
