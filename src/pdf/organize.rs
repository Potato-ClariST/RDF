//! A drop gap is measured in the original document, before removing any
//! selected pages. PDFium instead expects the final start of the moved block.
use super::*;
use std::ops::Range;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MovePlan {
    count: i32,
    selected: Vec<i32>,
    start: i32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Focus {
    pub active: i32,
    pub selected: Vec<i32>,
}

impl MovePlan {
    /// All indices are zero-based. Gap 0 is before page 0 and gap count is
    /// after the last page. Click order never changes document order.
    pub fn new(count: i32, selected: &[i32], gap: i32) -> Result<Self> {
        ensure!(
            count > 0 && (0..=count).contains(&gap),
            "無效的頁面插入位置"
        );
        ensure!(!selected.is_empty(), "請先選取要移動的頁面");
        ensure!(
            selected.iter().all(|p| (0..count).contains(p)),
            "所選頁面已不存在"
        );
        let mut selected = selected.to_vec();
        selected.sort_unstable();
        selected.dedup();
        let start = gap - selected.partition_point(|&p| p < gap) as i32;
        Ok(Self {
            count,
            selected,
            start,
        })
    }

    pub fn selection(&self) -> Range<i32> {
        self.start..self.start + self.selected.len() as i32
    }

    pub fn is_noop(&self) -> bool {
        self.selected.iter().copied().eq(self.selection())
    }

    /// Source page index at each output position.
    pub fn order(&self) -> Vec<i32> {
        let mut moved = self.selected.iter().copied().peekable();
        let mut output = Vec::with_capacity(self.count as usize);
        output.extend((0..self.count).filter(|p| moved.next_if_eq(p).is_none()));
        let index = self.start as usize;
        output.splice(index..index, self.selected.iter().copied());
        output
    }

    /// Output index of an original page, selected or otherwise.
    pub fn map_page(&self, old: i32) -> Option<i32> {
        if !(0..self.count).contains(&old) {
            return None;
        }
        Some(match self.selected.binary_search(&old) {
            Ok(rank) => self.start + rank as i32,
            Err(before) => {
                let kept = old - before as i32;
                if kept < self.start {
                    kept
                } else {
                    kept + self.selected.len() as i32
                }
            }
        })
    }

    pub(super) fn focus(&self, active: i32) -> Result<Focus> {
        Ok(Focus {
            active: self.map_page(active).context("目前頁面已不存在")?,
            selected: self.selection().collect(),
        })
    }
}

// A move belongs to the edge between two revisions. Transfer it with that
// undo/redo entry only. A later annotation or save never inherits it.
pub(super) struct Movement {
    from: u64,
    to: u64,
    active: i32,
    plan: MovePlan,
}

impl Movement {
    pub(super) fn arrival(&self, current: u64, restored: u64) -> Result<Focus> {
        if (current, restored) == (self.from, self.to) {
            self.plan.focus(self.active)
        } else {
            ensure!(
                (current, restored) == (self.to, self.from),
                "文件版本已變更，無法恢復頁面選取"
            );
            Ok(Focus {
                active: self.active,
                selected: self.plan.selected.clone(),
            })
        }
    }

    pub(super) fn bytes(&self) -> usize {
        self.plan.selected.capacity() * size_of::<i32>()
    }
}

impl<'a> Document<'a> {
    pub(super) fn reorder(
        &mut self,
        engine: &'a Pdfium,
        active: i32,
        plan: MovePlan,
    ) -> Result<()> {
        ensure!(self.access.edit, "此文件禁止重排頁面");
        ensure!(
            self.pdf.pages().len() == plan.count,
            "頁數已變更，請重新選取"
        );
        let destination = plan.map_page(active).context("目前頁面已不存在")?;
        if plan.is_noop() {
            return Ok(());
        }

        let mut before = self.snapshot()?;
        let budget = HISTORY_BYTES.saturating_sub(plan.selected.capacity() * size_of::<i32>());
        ensure!(before.bytes.len() <= budget, "復原紀錄超過 128 MiB");
        let bytes = Source::new(pdfium_edit::move_pages(
            engine,
            &before.bytes,
            &plan.selected,
            plan.start,
            budget,
        )?);
        let reopened = bytes.open(engine, None)?;
        ensure!(reopened.pages().len() == plan.count, "重排後的頁數不符");
        let order = plan.order();
        // Check the active page and both ends of the inserted block without
        // loading every sheet in a large document.
        for index in [destination, plan.start, plan.selection().end - 1] {
            let old = self.pdf.pages().get(order[index as usize])?;
            let new = reopened.pages().get(index)?;
            ensure!(
                old.width() == new.width()
                    && old.height() == new.height()
                    && old.rotation()? == new.rotation()?
                    && old.annotations().len() == new.annotations().len()
                    && visible_text(&old)? == visible_text(&new)?,
                "無法核對重排後的第 {} 頁，已保留原文件",
                index + 1
            );
        }
        before.movement = Some(Box::new(Movement {
            from: before.id,
            to: self.next_revision,
            active,
            plan,
        }));
        self.commit(reopened, bytes, before);
        Ok(())
    }
}

#[cfg(test)]
pub(super) fn verify<'a>(engine: &'a Engine) -> Result<()> {
    use lopdf::{Object as O, dictionary};
    use std::fs;

    // Existing fixture covers nested bookmarks, four kinds of choices and
    // text fields. Give its first page a link to the middle page and a note.
    let tmp = tempfile::tempdir()?;
    let input = tmp.path().join("Original.pdf");
    let output = tmp.path().join("Reordered.pdf");
    let mut fixture =
        lopdf::Document::load_mem(include_bytes!("../../tests/fixtures/phase4-navigation.pdf"))?;
    let pages = fixture.get_pages();
    let link = fixture.add_object(dictionary! {
        "Type"=>"Annot","Subtype"=>"Link","P"=>pages[&1],
        "Rect"=>vec![42.into(),40.into(),160.into(),66.into()],
        "Dest"=>vec![O::Reference(pages[&2]), O::from("Fit")]
    });
    let note = fixture.add_object(dictionary! {
        "Type"=>"Annot","Subtype"=>"Text","P"=>pages[&1],
        "Rect"=>vec![192.into(),40.into(),216.into(),64.into()],
        "Contents"=>O::string_literal("Keep this note")
    });
    fixture
        .get_dictionary_mut(pages[&1])?
        .get_mut(b"Annots")?
        .as_array_mut()?
        .extend([O::Reference(link), O::Reference(note)]);
    fixture.save(&input)?;
    let source = fs::read(&input)?;
    let mut doc = open(engine, input.clone())?;
    let apply = |doc: &mut Document<'a>, req| -> Result<Focus> {
        let Event::Updated(_, Refresh::Reordered(focus)) = doc.handle(engine, req)? else {
            anyhow::bail!("Expected group reorder focus")
        };
        Ok(focus)
    };
    let drop_at = |active, selected: &[i32], gap| {
        Request::Edit(
            active,
            Edit::MovePages(MovePlan::new(3, selected, gap).unwrap()),
        )
    };
    let focus = |active, selected: &[i32]| Focus {
        active,
        selected: selected.to_vec(),
    };
    assert_eq!(apply(&mut doc, drop_at(1, &[1, 2], 2))?, focus(1, &[1, 2]));
    assert!(!doc.info().dirty && doc.undo.is_empty());
    let stale = MovePlan::new(4, &[0, 2], 4)?;
    assert!(
        doc.handle(engine, Request::Edit(0, Edit::MovePages(stale)))
            .is_err()
    );
    assert!(doc.handle(engine, drop_at(3, &[0, 2], 3)).is_err());
    doc.access.edit = false;
    assert!(doc.handle(engine, drop_at(1, &[0, 2], 3)).is_err());
    doc.access.edit = true;
    assert_eq!(doc.revision, 0);

    let reference = text_layer(&doc.pdf, 0)?
        .fields
        .into_iter()
        .find(|f| f.name == "Reference")
        .context("Reference")?;
    let checked = || FormValue::Text {
        value: "Checked".into(),
        multiline: false,
    };
    doc.handle(
        engine,
        Request::Edit(
            0,
            Edit::FillForm {
                widget: reference.index,
                value: checked(),
            },
        ),
    )?;
    let render = |doc: &Document<'_>, page| draw(&doc.pdf, Render { page, width: 360 });
    let before = (0..3)
        .map(|i| render(&doc, i))
        .collect::<Result<Vec<_>>>()?;
    let previous = doc.revision;
    assert_eq!(
        apply(&mut doc, drop_at(1, &[2, 0, 2], 3))?,
        focus(0, &[1, 2])
    );
    assert_eq!(doc.undo.len(), 2);
    assert!(doc.info().can_undo_move && !doc.info().can_redo_move);
    let moved = doc.revision;
    assert_ne!(previous, moved);
    doc.handle(engine, Request::Save(output.clone()))?;
    assert!(!doc.info().dirty);
    assert_eq!(fs::read(&input)?, source);
    let reopened = open(engine, output.clone())?;
    for (index, old) in [1, 0, 2].into_iter().enumerate() {
        assert_eq!(render(&reopened, index as i32)?.pixels, before[old].pixels);
    }
    let info = reopened.info();
    for (title, expected) in [
        ("Print request", 1),
        ("Archive copy", 2),
        ("Review proof", 0),
        ("Review checklist", 0),
    ] {
        assert_eq!(
            info.outline
                .iter()
                .find(|b| b.title == title)
                .and_then(|b| b.page),
            Some(expected)
        );
    }
    let layer = text_layer(&reopened.pdf, 1)?;
    assert_eq!(layer.fields.len(), 5);
    assert!(
        layer
            .fields
            .iter()
            .any(|f| f.name == "Reference" && f.value == checked())
    );
    assert!(
        layer
            .links
            .iter()
            .any(|l| matches!(l.target, links::Target::Page { page: 0, .. }))
    );
    assert!(
        layer
            .annotations
            .iter()
            .any(|a| a.note.as_deref() == Some("Keep this note"))
    );
    assert_eq!(
        text_layer(&reopened.pdf, 2)?.fields[0].name,
        "Approval code"
    );
    let independent = lopdf::Document::load(&output)?;
    let ids = independent.get_pages();
    let annotations = independent
        .get_dictionary(ids[&2])?
        .get(b"Annots")?
        .as_array()?;
    for annot in annotations {
        let object = independent.get_dictionary(annot.as_reference()?)?;
        assert_eq!(object.get(b"P")?.as_reference()?, ids[&2]);
        if let Ok(dest) = object.get(b"Dest") {
            assert_eq!(dest.as_array()?[0].as_reference()?, ids[&1]);
        }
    }
    if let Some(directory) = std::env::var_os("RDF_VERIFY_ORGANIZE") {
        fs::copy(&input, Path::new(&directory).join("Original.pdf"))?;
        fs::copy(&output, Path::new(&directory).join("Reordered.pdf"))?;
    }

    // Another edit, undo, a no-op and a branch exercise the movement data
    // across both stacks without inheriting a previous selection.
    doc.handle(engine, Request::Edit(0, Edit::Rotate))?;
    assert!(!doc.info().can_undo_move && !doc.info().can_redo_move);
    assert!(matches!(
        doc.handle(engine, Request::Undo)?,
        Event::Updated(_, Refresh::Layout)
    ));
    assert!(doc.info().can_undo_move && !doc.info().can_redo_move);
    assert_eq!(doc.revision, moved);
    assert_eq!(apply(&mut doc, Request::Undo)?, focus(1, &[0, 2]));
    assert!(!doc.info().can_undo_move && doc.info().can_redo_move);
    assert_eq!(doc.revision, previous);
    apply(&mut doc, drop_at(0, &[0, 1], 0))?;
    assert_eq!(doc.redo.len(), 2);
    assert_eq!(apply(&mut doc, Request::Redo)?, focus(0, &[1, 2]));
    assert!(!doc.info().dirty);
    assert!(matches!(
        doc.handle(engine, Request::Redo)?,
        Event::Updated(_, Refresh::Layout)
    ));
    doc.handle(engine, Request::Undo)?;
    assert_eq!(apply(&mut doc, drop_at(2, &[0, 2], 0))?, focus(1, &[0, 1]));
    assert!(doc.redo.is_empty());
    assert_eq!(apply(&mut doc, Request::Undo)?, focus(2, &[0, 2]));
    assert_eq!(apply(&mut doc, Request::Undo)?, focus(1, &[0, 2]));
    assert!(matches!(
        doc.handle(engine, Request::Undo)?,
        Event::Updated(_, Refresh::Layout)
    ));
    assert_eq!(doc.revision, 0);
    assert!(matches!(
        doc.handle(engine, Request::Redo)?,
        Event::Updated(_, Refresh::Layout)
    ));
    assert_eq!(apply(&mut doc, Request::Redo)?, focus(0, &[1, 2]));
    assert_eq!(apply(&mut doc, Request::Redo)?, focus(1, &[0, 1]));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn group_drop_gaps_are_measured_before_removal() -> Result<()> {
        for (gap, expected) in [
            (0, [1, 3, 4, 0, 2, 5]),
            (1, [0, 1, 3, 4, 2, 5]),
            (2, [0, 1, 3, 4, 2, 5]),
            (3, [0, 2, 1, 3, 4, 5]),
            (4, [0, 2, 1, 3, 4, 5]),
            (5, [0, 2, 1, 3, 4, 5]),
            (6, [0, 2, 5, 1, 3, 4]),
        ] {
            let plan = MovePlan::new(6, &[4, 1, 3, 1], gap)?;
            assert_eq!(plan.order(), expected);
            assert!(!plan.is_noop());
            assert_eq!(plan.map_page(-1), None);
            assert_eq!(plan.map_page(6), None);
        }
        for gap in 1..=4 {
            assert!(MovePlan::new(6, &[1, 2, 3], gap)?.is_noop());
        }
        for (count, selected, gap) in [
            (0, vec![], 0),
            (3, vec![], 0),
            (3, vec![0], -1),
            (3, vec![1], 4),
            (3, vec![-1], 3),
            (3, vec![3], 0),
        ] {
            assert!(MovePlan::new(count, &selected, gap).is_err());
        }
        Ok(())
    }

    #[test]
    fn every_selection_and_gap_is_a_stable_permutation() -> Result<()> {
        for count in 1..=8 {
            let pages = || 0..count;
            for mask in 1..(1 << count) {
                let selected = pages().filter(|p| mask & (1 << p) != 0).collect::<Vec<_>>();
                for gap in 0..=count {
                    let plan = MovePlan::new(count, &selected, gap)?;
                    let order = plan.order();
                    assert_eq!(plan.is_noop(), order.iter().copied().eq(pages()));
                    let kept = |p: &i32| !selected.contains(p);
                    assert!(order.iter().copied().filter(kept).eq(pages().filter(kept)));
                    assert!(
                        plan.selection()
                            .map(|i| order[i as usize])
                            .eq(selected.iter().copied())
                    );
                    for (index, original) in order.into_iter().enumerate() {
                        assert_eq!(plan.map_page(original), Some(index as i32));
                    }
                }
            }
        }
        Ok(())
    }
}
