//! Reading preferences only affect the canvas, independently of the UI theme.
use super::*;
use pdf::PaperColors;

mod column;

const PAPER_KEY: &str = "rdf.document_colors";

#[derive(Default)]
pub(super) struct Settings {
    paper: PaperColors,
    paper_changed: bool,
    column: column::Column,
}

impl Settings {
    pub(super) fn load(&mut self, storage: Option<&dyn eframe::Storage>) {
        self.column.load(storage);
        self.paper = match storage.and_then(|s| s.get_string(PAPER_KEY)).as_deref() {
            Some("dark") => PaperColors::Dark,
            Some("contrast") => PaperColors::HighContrast,
            _ => PaperColors::Original,
        };
    }

    pub(super) fn save(&mut self, storage: &mut dyn eframe::Storage) {
        self.column.save(storage);
        if std::mem::take(&mut self.paper_changed) {
            let value = match self.paper {
                PaperColors::Original => "original",
                PaperColors::Dark => "dark",
                PaperColors::HighContrast => "contrast",
            };
            storage.set_string(PAPER_KEY, value.to_owned());
        }
    }

    pub(super) fn paper_for(&self, key: Render) -> PaperColors {
        if key.width == THUMB_WIDTH {
            PaperColors::Original
        } else {
            self.paper
        }
    }

    pub(super) fn request(&self, key: Render) -> Request {
        match self.paper_for(key) {
            PaperColors::Original => Request::Draw(key),
            paper => Request::DrawView(key, paper),
        }
    }

    pub(super) fn selection(&self) -> Color32 {
        match self.paper {
            PaperColors::Original => Color32::from_rgba_unmultiplied(37, 100, 240, 95),
            PaperColors::Dark => Color32::from_rgba_unmultiplied(26, 130, 248, 103),
            PaperColors::HighContrast => Color32::from_rgba_unmultiplied(0, 129, 255, 122),
        }
    }
}

impl Reader {
    fn change_paper(&mut self, paper: PaperColors) {
        if self.reading.paper == paper {
            return;
        }
        self.reading.paper = paper;
        self.reading.paper_changed = true;
        self.textures.retain(|key, _| key.width == THUMB_WIDTH);
        self.failed.retain(|key| key.width == THUMB_WIDTH);
        // Keep the queue bounded. Results from the previous palette still
        // release their pending slot, but are discarded before GPU upload.
    }

    pub(super) fn reading_options(&mut self, ui: &mut Ui) {
        ui.separator();
        ui.small("文件顏色");
        for (paper, label) in [
            (PaperColors::Original, "原色"),
            (PaperColors::Dark, "深色紙張"),
            (PaperColors::HighContrast, "高對比"),
        ] {
            if ui
                .selectable_label(self.reading.paper == paper, label)
                .on_hover_text("只改變閱讀畫面，圖片與掃描頁保留原色。複製、列印及儲存不受影響。")
                .clicked()
            {
                self.change_paper(paper);
                ui.close();
            }
        }
    }
}

#[cfg(test)]
mod tests;
