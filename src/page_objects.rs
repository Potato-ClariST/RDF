//! Editing a single top-level item in the page's painting order.
//! All coordinates crossing the UI boundary refer to the displayed crop box.
use anyhow::{Result, ensure};
use eframe::egui::{Pos2, Rect, pos2};
use pdfium_render::prelude::*;

use crate::pdf::{document_rect, viewport_bounds};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Text,
    Image,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Item {
    pub index: usize,
    pub bounds: Rect,
    pub kind: Kind,
}

#[derive(Clone, Copy)]
pub enum Change {
    Transform(Rect),
    Remove,
}

#[derive(Clone, Copy)]
pub struct Edit {
    pub item: Item,
    pub change: Change,
}

fn inside(bounds: Rect) -> bool {
    bounds.is_finite()
        && bounds.is_positive()
        && Rect::from_min_max(Pos2::ZERO, pos2(1., 1.))
            .expand(0.00001)
            .contains_rect(bounds)
}

pub fn kind_of(object: &PdfPageObject<'_>, bounds: Rect) -> Option<Kind> {
    if !inside(bounds) || !object.is_active().ok()? {
        return None;
    }
    let kind = if let Some(text) = object.as_text_object() {
        match text.render_mode() {
            PdfPageTextRenderMode::FilledUnstroked
            | PdfPageTextRenderMode::FilledThenStroked
            | PdfPageTextRenderMode::StrokedUnfilled => Kind::Text,
            _ => return None,
        }
    } else {
        object.as_image_object()?;
        Kind::Image
    };
    // A clip path can hide the item or parts of it after a move.
    object
        .get_clip_path()
        .is_none_or(|path| path.is_empty())
        .then_some(kind)
}

fn close(a: Rect, b: Rect) -> bool {
    (a.min - b.min).abs().max((a.max - b.max).abs()).max_elem() <= 0.0004
}

impl Item {
    pub(crate) fn check(
        self,
        page: &PdfPage<'_>,
        is_visual_mark: impl FnOnce() -> bool,
    ) -> Result<()> {
        let object = page.objects().get(self.index)?;
        let bounds = viewport_bounds(page, object.bounds()?.to_rect())?;
        ensure!(
            kind_of(&object, bounds) == Some(self.kind) && close(self.bounds, bounds),
            "物件已變更或無法編輯，請重新選取"
        );
        if self.kind == Kind::Image {
            // Do not separate a scanned page from its searchable OCR text.
            for other in page.objects().iter() {
                if other
                    .as_text_object()
                    .is_some_and(|t| t.render_mode() == PdfPageTextRenderMode::Invisible)
                    && bounds.intersects(viewport_bounds(page, other.bounds()?.to_rect())?)
                {
                    // The PDF worker rechecks the specific tagged image in
                    // the current revision. Unmarked scans stay locked.
                    ensure!(
                        is_visual_mark(),
                        "此圖片下有隱藏文字層，為保留文字位置，無法單獨編輯圖片"
                    );
                    break;
                }
            }
        }
        Ok(())
    }
}

impl Edit {
    pub fn apply(
        self,
        page: &mut PdfPage<'_>,
        is_visual_mark: impl FnOnce() -> bool,
    ) -> Result<()> {
        let item = self.item;
        item.check(page, is_visual_mark)?;
        let mut object = page.objects().get(item.index)?;
        let original = object.bounds()?.to_rect();
        match self.change {
            Change::Transform(target) => {
                ensure!(inside(target), "請將物件保留在頁面內");
                let ratio = target.size() / item.bounds.size();
                ensure!(
                    ratio.is_finite() && (ratio.x - ratio.y).abs() <= 0.002 * ratio.x.max(1.0),
                    "請維持物件的原始比例"
                );
                let scale = ratio.x;
                let dest = document_rect(page, target)?;
                // Work in PDF points after undoing page rotation. Using the
                // old lower-left anchor also preserves sheared and rotated CTMs.
                let matrix = object.matrix()?;
                let e = dest.left().value + (matrix.e() - original.left().value) * scale;
                let f = dest.bottom().value + (matrix.f() - original.bottom().value) * scale;
                object.reset_matrix(PdfMatrix::new(
                    matrix.a() * scale,
                    matrix.b() * scale,
                    matrix.c() * scale,
                    matrix.d() * scale,
                    e,
                    f,
                ))?;
                drop(object);
            }
            Change::Remove => {
                drop(object);
                drop(page.objects_mut().remove_object_at_index(item.index)?);
            }
        }
        page.regenerate_content()?;
        Ok(())
    }

    /// Reject an unexpected regeneration before updating history.
    pub fn verify(self, old: &PdfPage<'_>, new: &PdfPage<'_>) -> Result<()> {
        let removed = usize::from(matches!(self.change, Change::Remove));
        let error = "無法保留其他頁面物件，文件未更改";
        ensure!(old.objects().len() == new.objects().len() + removed, error);
        let before = old.text()?;
        let after = new.text()?;
        for (i, source) in old.objects().iter().enumerate() {
            if removed == 1 && i == self.item.index {
                continue;
            }
            let out = new
                .objects()
                .get(if i > self.item.index { i - removed } else { i })?;
            ensure!(source.object_type() == out.object_type(), error);
            if let Some(run) = source.as_text_object() {
                ensure!(
                    out.as_text_object()
                        .is_some_and(|t| crate::placed_text::same_run(
                            &before.for_object(run),
                            &after.for_object(t)
                        )),
                    error
                );
            }
            if i == self.item.index
                && let Change::Transform(target) = self.change
            {
                let actual = viewport_bounds(new, out.bounds()?.to_rect())?;
                ensure!(
                    close(actual, target) && inside(actual),
                    "無法確認物件的新位置，文件未更改"
                );
            } else if let Ok(previous) = source.bounds() {
                let a = viewport_bounds(old, previous.to_rect())?;
                let b = viewport_bounds(new, out.bounds()?.to_rect())?;
                ensure!(close(a, b), error);
            }
        }
        Ok(())
    }
}
