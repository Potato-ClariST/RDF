use super::*;

impl Writer<'_> {
    pub(super) fn section(&mut self, section: &Section) -> Result<()> {
        self.start(section.size, section.background)?;
        let b = section.body;
        let mut y = b.y;
        for block in &section.blocks {
            self.pkg.job.check()?;
            match block {
                Block::Text(t) => {
                    let height = t.size * 1.32;
                    ensure!(height <= b.h, FIT);
                    y += t.before;
                    for value in self.wrap(t, t.size, b.w)? {
                        if y + height > b.y + b.h {
                            self.next(section, &mut y)?;
                        }
                        self.line(t, value, t.size, Bounds::new(b.x, y, b.w, height))?;
                        y += height;
                    }
                    y += t.after;
                }
                Block::Picture(pic) => {
                    let Some(image) = self.images.get(pic, self.pkg, &mut self.pdf, self.notes)?
                    else {
                        continue;
                    };
                    let width = if pic.width > 0. {
                        pic.width
                    } else {
                        image.width * 0.75
                    };
                    let height = if pic.height > 0. {
                        pic.height
                    } else {
                        width * image.height / image.width
                    };
                    let scale = (b.w / width).min(b.h / height).min(1.);
                    let (width, height) = (width * scale, height * scale);
                    ensure!(
                        width.is_finite() && height.is_finite() && width > 0. && height > 0.,
                        FIT
                    );
                    if y + height > b.y + b.h {
                        self.next(section, &mut y)?;
                    }
                    self.paint_image(image, Bounds::new(b.x, y, width, height))?;
                    y += height + 6.;
                }
                Block::Table(table) => self.grid(table, b, &mut y, Some(section))?,
                Block::Break => {
                    if self.page.placed || y > b.y {
                        self.next(section, &mut y)?;
                    }
                }
            }
        }
        for frame in &section.frames {
            self.pkg.job.check()?;
            self.frame(frame)?;
        }
        self.end()
    }

    pub(super) fn next(&mut self, section: &Section, y: &mut f32) -> Result<()> {
        self.end()?;
        self.start(section.size, section.background)?;
        *y = section.body.y;
        Ok(())
    }

    fn frame(&mut self, frame: &Frame) -> Result<()> {
        let b = frame.bounds;
        self.rect(b, frame.fill, false)?;
        let mut text = Vec::new();
        for block in &frame.blocks {
            match block {
                Block::Text(t) => text.push(t),
                Block::Table(table) => {
                    let mut y = b.y;
                    self.grid(table, b, &mut y, None)?;
                }
                Block::Picture(pic) => {
                    if let Some(image) =
                        self.images.get(pic, self.pkg, &mut self.pdf, self.notes)?
                    {
                        self.paint_image(image, b)?;
                    }
                }
                Block::Break => {}
            }
        }
        if !text.iter().any(|t| !t.value.trim().is_empty()) {
            return Ok(());
        }
        let inner = b.inset(3.);
        for factor in [1., 0.94, 0.87, 0.8, 0.72, 0.65, 0.56, 0.49, 0.4, 0.33, 0.25] {
            let mut y = inner.y;
            let mut lines = Vec::new();
            let mut fits = true;
            for t in &text {
                let size = (t.size * factor).max(5.);
                if size > inner.w {
                    fits = false;
                    break;
                }
                let height = size * 1.25;
                for value in self.wrap(t, size, inner.w)? {
                    lines.push((*t, value, size, Bounds::new(inner.x, y, inner.w, height)));
                    y += height;
                }
                if y > inner.y + inner.h {
                    fits = false;
                    break;
                }
                y += t.after * factor;
            }
            if fits {
                for (t, value, size, rect) in lines {
                    self.line(t, value, size, rect)?;
                }
                return Ok(());
            }
        }
        anyhow::bail!(FIT)
    }
}
