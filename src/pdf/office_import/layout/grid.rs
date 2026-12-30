use super::*;

struct CellLayout<'a> {
    text: &'a Text,
    lines: Vec<&'a str>,
    fill: Option<Color>,
    width: f32,
    size: f32,
}

struct RowLayout<'a> {
    cells: Vec<CellLayout<'a>>,
    height: f32,
    break_after: bool,
}

impl Writer<'_> {
    fn rows<'a>(
        &self,
        table: &'a Table,
        widths: &[f32],
        factor: f32,
    ) -> Result<Vec<RowLayout<'a>>> {
        let mut rows = Vec::new();
        for row in &table.rows {
            self.pkg.job.check()?;
            let mut height = row.height.max(0.);
            let mut cells = Vec::new();
            let mut index = 0;
            for cell in &row.cells {
                let end = index + cell.span.max(1);
                let width = widths[index..end].iter().sum::<f32>();
                let size = (cell.text.size * factor).max(5.);
                let lines = self.wrap(&cell.text, size, width - 8.)?;
                height = height.max(lines.len() as f32 * size * 1.25 + 6.);
                cells.push(CellLayout {
                    text: &cell.text,
                    lines,
                    fill: cell.fill,
                    width,
                    size,
                });
                index = end;
            }
            rows.push(RowLayout {
                cells,
                height,
                break_after: row.break_after,
            });
        }
        Ok(rows)
    }

    fn row(&mut self, row: &RowLayout<'_>, mut x: f32, y: &mut f32) -> Result<()> {
        for cell in &row.cells {
            let bounds = Bounds::new(x, *y, cell.width, row.height);
            self.rect(bounds, cell.fill, true)?;
            let height = cell.size * 1.25;
            let mut top = *y + (row.height - height * cell.lines.len() as f32) * 0.5;
            for line in &cell.lines {
                let rect = Bounds::new(x + 4., top, cell.width - 8., height);
                self.line(cell.text, line, cell.size, rect)?;
                top += height;
            }
            x += cell.width;
        }
        self.page.placed = true;
        *y += row.height;
        Ok(())
    }

    pub(super) fn grid(
        &mut self,
        table: &Table,
        b: Bounds,
        y: &mut f32,
        section: Option<&Section>,
    ) -> Result<()> {
        let count = table
            .rows
            .iter()
            .map(|row| row.cells.iter().map(|c| c.span.max(1)).sum::<usize>())
            .max()
            .unwrap_or_default()
            .max(table.widths.len());
        if count == 0 {
            return Ok(());
        }
        let mut widths = table.widths.clone();
        widths.resize(count, 72.);
        for w in &mut widths {
            *w = w.clamp(18., 1800.);
        }
        let scale = b.w / widths.iter().sum::<f32>();
        for width in &mut widths {
            *width *= scale;
        }
        ensure!(widths.iter().all(|w| w.is_finite() && *w > 10.), FIT);
        let mut rows = self.rows(table, &widths, 1.)?;
        if section.is_none() {
            for factor in [0.9, 0.8, 0.7, 0.6, 0.5, 0.4, 0.3] {
                if rows.iter().map(|row| row.height).sum::<f32>() <= b.h + 0.1 {
                    break;
                }
                rows = self.rows(table, &widths, factor)?;
            }
        }
        let bottom = b.y + b.h;
        for (index, row) in rows.iter().enumerate() {
            self.pkg.job.check()?;
            let forced = index > 0 && rows[index - 1].break_after;
            if forced || *y + row.height > bottom + 0.1 {
                let Some(section) = section else {
                    anyhow::bail!(FIT);
                };
                self.next(section, y)?;
                if table.header && index > 0 && rows[0].height + row.height <= b.h {
                    self.row(&rows[0], b.x, y)?;
                }
            }
            ensure!(*y + row.height <= bottom + 0.1, FIT);
            self.row(row, b.x, y)?;
        }
        *y += 10.;
        Ok(())
    }
}
