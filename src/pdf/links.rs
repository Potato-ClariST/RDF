//! Only page jumps and explicitly confirmed web links are actionable in RDF.
use super::*;
use url::Url;

pub struct Link {
    pub bounds: Rect,
    pub quads: Vec<Rect>,
    pub target: Target,
}

impl Link {
    pub fn hit(&self, point: Pos2) -> bool {
        self.bounds.contains(point)
            && (self.quads.is_empty() || self.quads.iter().any(|r| r.contains(point)))
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum View {
    Current,
    Page,
    Width,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Target {
    Page { page: i32, view: View, top: f32 },
    Web(Url),
    Unsupported,
}

fn website(raw: &str) -> Option<Url> {
    if raw.len() > 4096
        || raw
            .chars()
            .any(|c| c.is_control() || c.is_whitespace() || c == '\\')
    {
        return None;
    }
    let (_, rest) = raw.split_once("://")?;
    let authority = rest.split(['/', '?', '#']).next()?;
    if authority.is_empty() || authority.contains('@') {
        return None;
    }
    let url = Url::parse(raw).ok()?;
    (matches!(url.scheme(), "http" | "https")
        && url.has_host()
        && url.username().is_empty()
        && url.password().is_none())
    .then_some(url)
}

fn destination(pdf: &PdfDocument<'_>, dest: PdfDestination<'_>) -> Option<Target> {
    use PdfDestinationViewSettings::*;
    let page = dest.page_index().ok()?;
    if !(0..pdf.pages().len()).contains(&page) {
        return None;
    }
    let (view, top) = match dest.view_settings().ok() {
        Some(FitPageToWindow | FitBoundsToWindow) => (View::Page, None),
        Some(FitPageHorizontallyToWindow(y) | FitBoundsHorizontallyToWindow(y)) => (View::Width, y),
        Some(SpecificCoordinatesAndZoom(_, y, _)) => (View::Current, y),
        _ => (View::Current, None),
    };
    let top = top
        .and_then(|y| {
            let (_, y) = pdf
                .pages()
                .get(page)
                .ok()?
                .points_to_pixels(PdfPoints::ZERO, y, &page_grid())
                .ok()?;
            Some((y as f32 / PAGE_GRID as f32).clamp(0., 1.))
        })
        .unwrap_or(0.);
    Some(Target::Page { page, view, top })
}

pub(super) fn target(pdf: &PdfDocument<'_>, link: PdfLink<'_>) -> Target {
    if let Some(dest) = link.destination() {
        return destination(pdf, dest).unwrap_or(Target::Unsupported);
    }
    if let Some(action) = link.action() {
        if let Some(dest) = action
            .as_local_destination_action()
            .and_then(|a| a.destination().ok())
        {
            return destination(pdf, dest).unwrap_or(Target::Unsupported);
        }
        if let Some(url) = action
            .as_uri_action()
            .and_then(|a| a.uri().ok())
            .and_then(|raw| website(&raw))
        {
            return Target::Web(url);
        }
    }
    Target::Unsupported
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accept_only_explicit_http_links_with_a_host_and_without_credentials() {
        for raw in [
            "https://example.invalid/report?q=2#here",
            "HTTP://example.invalid:8000",
        ] {
            assert!(website(raw).is_some());
        }
        for raw in [
            "",
            "/relative",
            "file:///document.pdf",
            "mailto:recipient@example.invalid",
            "javascript:void(0)",
            "example.invalid",
            "https:example.invalid",
            "https:///x",
            "https://a@b",
            "https://user:pass@host",
            "https://bad path",
            "http://host\nfoo",
            "https://a\\b",
        ] {
            assert!(website(raw).is_none(), "{raw}");
        }
        assert!(website(&format!("https://example.invalid/{}", "a".repeat(4096))).is_none());
    }
}
