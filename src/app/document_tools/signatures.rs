//! Offline verification report. A correct signature does not by itself attest
//! to the signer's identity or the trustworthiness of the reported time.
use super::*;
use crate::signature::{Chain, Evidence, Identity, Report, Revocation};
#[cfg(test)]
mod tests;

pub(super) fn show(ctx: &Context, reports: &[Report], copy: bool, colors: Palette) -> bool {
    let modal = Modal::new(Id::new("signatures")).show(ctx, |ui| {
        let size = ctx.content_rect().size();
        ui.set_width((size.x - 58.).clamp(340., 628.));
        ui.spacing_mut().item_spacing = vec2(8., 5.);
        ui.horizontal(|ui| {
            ui.heading("數位簽章驗證");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.colored_label(colors.muted, "離線驗證");
            });
        });
        ui.add_space(4.);
        if reports.is_empty() {
            ui.label("此文件沒有可驗證的數位簽章。");
        }
        let height = (size.y - 162.).max(126.);
        let scroll = ScrollArea::vertical()
            .max_height(height)
            .animated(false)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                let style = Style { copy, colors };
                for (n, report) in reports.iter().enumerate() {
                    ui.push_id(n, |ui| style.report(ui, report, n + 1));
                    if n + 1 < reports.len() {
                        ui.add_space(10.);
                    }
                }
                if ui.memory(|m| m.top_modal_layer()) == Some(ui.layer_id()) {
                    let pressed = |key| keyboard::take(ctx, key, false, false);
                    if pressed(Key::Home) {
                        ui.scroll_to_rect(ui.min_rect(), Some(Align::Min));
                    } else if pressed(Key::End) {
                        ui.scroll_to_rect(ui.min_rect(), Some(Align::Max));
                    } else if pressed(Key::PageDown) {
                        ui.scroll_with_delta(vec2(0., 32. - height));
                    } else if pressed(Key::PageUp) {
                        ui.scroll_with_delta(vec2(0., height - 32.));
                    }
                }
            });
        ui.separator();
        ui.add(
            Label::new(
                RichText::new("只使用本機快取與檔案內的證據。撤銷狀態未知時，請另行核對。")
                    .small()
                    .color(colors.muted),
            )
            .wrap(),
        );
        let close = ui
            .with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add(primary("關閉", colors)).clicked()
            })
            .inner;
        (close, scroll.id)
    });
    let (clicked, id) = modal.inner;
    if clicked || modal.should_close() {
        // This modal is shared by all documents. The next one should always
        // start with its first result, even after checking a long chain.
        scroll_area::State::default().store(ctx, id);
        true
    } else {
        false
    }
}

struct Style {
    copy: bool,
    colors: Palette,
}
impl Style {
    fn row(&self, ui: &mut Ui, key: &str, text: impl Into<String>, color: Color32) {
        ui.horizontal_top(|ui| {
            ui.allocate_ui_with_layout(vec2(77., 17.), Layout::top_down(Align::Min), |ui| {
                ui.label(RichText::new(key).color(self.colors.muted));
            });
            ui.add(
                Label::new(RichText::new(text.into()).color(color))
                    .selectable(self.copy)
                    .wrap(),
            );
        });
    }
    fn report(&self, ui: &mut Ui, report: &Report, n: usize) {
        let c = self.colors;
        let color = match &report.identity {
            Some(identity)
                if report.complete
                    && identity.chain_ok
                    && !matches!(identity.timestamp, Evidence::Rejected(_))
                    && !matches!(&identity.timestamp,Evidence::Attached(t) if !t.accepted) =>
            {
                c.accent
            }
            Some(_) if report.complete => c.text,
            _ => c.error,
        };
        Frame::new()
            .fill(c.sidebar)
            .corner_radius(6.)
            .inner_margin(Margin::symmetric(10, 7))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.add(
                    Label::new(
                        RichText::new(format!("簽章 {n}　{}", report.message))
                            .strong()
                            .color(color),
                    )
                    .wrap()
                    .selectable(self.copy),
                );
            });
        if let Some(rev) = &report.revision {
            let label = if rev.covered == rev.total {
                format!("目前整份文件 · {} 位元組", rev.total)
            } else {
                format!(
                    "{} / {} 位元組 · 其後 {} 位元組未涵蓋",
                    rev.covered,
                    rev.total,
                    rev.total - rev.covered
                )
            };
            self.row(
                ui,
                if report.identity.is_some() {
                    "簽署版本"
                } else {
                    "聲稱範圍"
                },
                label,
                if rev.covered == rev.total {
                    c.text
                } else {
                    c.error
                },
            );
            if report.identity.is_none() {
                self.row(ui, "簽章格式", &rev.format, c.text);
            }
        }
        let Some(identity) = &report.identity else {
            self.row(ui, "信任狀態", "未能驗證，請勿依賴這個簽章。", c.error);
            return;
        };
        let is_stamp = matches!(identity.timestamp, Evidence::Document { .. });
        let role = if is_stamp {
            "時間戳機構"
        } else {
            "憑證名稱"
        };
        self.row(ui, role, &identity.name, c.text);
        self.chain_status(ui, &identity.chain);
        self.timestamp(ui, identity);
        if !identity.current {
            self.row(ui, "目前效期", "憑證已過期或尚未生效", c.error);
        }
        let ref_time = if is_stamp {
            "時間戳所載時間（檢查時間戳機構）"
        } else if identity.historical {
            "已核實的時間戳"
        } else {
            "目前系統時間"
        };
        self.row(ui, "驗證基準", ref_time, c.text);
        if !matches!(identity.digest, "SHA-256" | "SHA-384" | "SHA-512") {
            self.row(ui, "摘要警示", identity.digest, c.error);
        }
        CollapsingHeader::new("簽章與憑證鏈詳細資料")
            .id_salt("signer-details")
            .show(ui, |ui| {
                if let Some(rev) = &report.revision {
                    self.row(
                        ui,
                        "簽章格式",
                        format!("{} · {}", rev.format, identity.digest),
                        c.text,
                    );
                    self.row(ui, "交叉參照", format!("位元組位置 {}", rev.xref), c.text);
                }
                self.chain_details(ui, &identity.chain);
            });
        match &identity.timestamp {
            Evidence::Attached(stamp) => {
                CollapsingHeader::new("時間戳機構詳細資料")
                    .id_salt("tsa-details")
                    .show(ui, |ui| {
                        self.row(ui, "機構", &stamp.authority, c.text);
                        self.row(ui, "原則識別碼", &stamp.policy, c.text);
                        self.row(ui, "時間摘要", stamp.digest, c.text);
                        self.chain_status(ui, &stamp.chain);
                        self.chain_details(ui, &stamp.chain);
                    });
            }
            Evidence::Document { policy, .. } => self.row(ui, "原則識別碼", policy, c.text),
            _ => {}
        }
    }

    fn timestamp(&self, ui: &mut Ui, identity: &Identity) {
        let c = self.colors;
        let (label, color) = match &identity.timestamp {
            Evidence::Missing => ("未附加可驗證的時間戳記".into(), c.muted),
            Evidence::Rejected(error) => (error.clone(), c.error),
            Evidence::Attached(stamp) => (
                format!("{} · {}", stamp.date, stamp.reason),
                if stamp.accepted { c.accent } else { c.error },
            ),
            Evidence::Document { date, reason, .. } => (
                format!("{date} · {reason}"),
                if identity.chain_ok { c.accent } else { c.error },
            ),
        };
        self.row(ui, "時間戳記", label, color);
    }

    fn chain_status(&self, ui: &mut Ui, chain: &Chain) {
        let c = self.colors;
        self.row(
            ui,
            "憑證信任",
            chain.summary(),
            if chain.trusted() { c.accent } else { c.error },
        );
        self.row(
            ui,
            "撤銷狀態",
            chain.revocation.label(),
            match chain.revocation {
                Revocation::Revoked => c.error,
                Revocation::Clear => c.text,
                _ => c.muted,
            },
        );
    }

    fn chain_details(&self, ui: &mut Ui, chain: &Chain) {
        let c = self.colors;
        if !chain.problems.is_empty() {
            self.row(ui, "檢查結果", chain.problems.join("、"), c.error);
        }
        self.row(
            ui,
            "Windows",
            format!("鏈 0x{:08X} · 原則 0x{:08X}", chain.status, chain.policy),
            c.muted,
        );
        for (n, link) in chain.path.iter().enumerate() {
            ui.separator();
            self.row(ui, &format!("憑證 {}", n + 1), &link.subject, c.text);
            self.row(ui, "簽發者", &link.issuer, c.text);
            self.row(ui, "有效期", &link.validity, c.text);
            self.row(ui, "指紋 SHA-256", &link.fingerprint, c.text);
            self.row(
                ui,
                "撤銷狀態",
                link.revocation.label(),
                if link.revocation == Revocation::Revoked {
                    c.error
                } else {
                    c.text
                },
            );
            if link.status != 0 || link.revocation_error != 0 {
                self.row(
                    ui,
                    "狀態碼",
                    format!(
                        "鏈 0x{:08X} · 撤銷 0x{:08X}",
                        link.status, link.revocation_error
                    ),
                    c.muted,
                );
            }
        }
    }
}
