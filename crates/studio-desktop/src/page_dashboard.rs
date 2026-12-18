//! The Dashboard page (Ctrl+Shift+D): what every chat is doing now, what happened lately, the files
//! the work touched, and how many tokens you used (today, this week, this month, all time).
use crate::anim;
use crate::chat::Item;
use crate::net::Tag;
use crate::theme::{self, ic};
use crate::ui::{card, short_label, sv};
use crate::{Action, Page, Studio};
use eframe::egui::{self, Color32, CornerRadius, Margin, RichText, Stroke};
use serde_json::Value;

/// Big numbers short: 1.2M, 34.5k.
pub(crate) fn fmt_n(n: f64) -> String {
    if n >= 1e9 {
        format!("{:.1}B", n / 1e9)
    } else if n >= 1e6 {
        format!("{:.1}M", n / 1e6)
    } else if n >= 1e4 {
        format!("{:.1}k", n / 1e3)
    } else {
        format!("{n:.0}")
    }
}

/// The files a chat wrote or edited, newest first, each once.
fn touched(items: &[Item]) -> Vec<(String, &'static str)> {
    let mut out: Vec<(String, &'static str)> = Vec::new();
    for it in items.iter().rev() {
        if let Item::Tool { name, input, error: false, .. } = it {
            let v: Value = serde_json::from_str(input).unwrap_or(Value::Null);
            let p = v.get("file_path").or_else(|| v.get("notebook_path")).and_then(Value::as_str).unwrap_or_default();
            let verb = match name.as_str() {
                "Write" => "written",
                "Edit" | "MultiEdit" | "NotebookEdit" => "edited",
                _ => continue,
            };
            if !p.is_empty() && !out.iter().any(|(q, _)| q == p) {
                out.push((p.to_string(), verb));
            }
        }
        if let Item::Media { path } = it
            && !out.iter().any(|(q, _)| q == path)
        {
            out.push((path.clone(), "made"));
        }
    }
    out
}

fn section(ui: &mut egui::Ui, title: &str) {
    ui.add_space(14.0);
    ui.label(RichText::new(title).size(15.0).family(theme::bold()).color(theme::accent()));
    ui.add_space(4.0);
}

impl Studio {
    pub(crate) fn dashboard_page(&mut self, ui: &mut egui::Ui) {
        // usage: asked for once when the page opens, then every two minutes
        let stale = self.usage_at.is_none_or(|t| t.elapsed().as_secs() > 120);
        if stale && self.engine_ok {
            self.usage_at = Some(std::time::Instant::now());
            let session = self.tabs.get(self.current).map(|t| t.claude.clone()).unwrap_or_default();
            let q = if session.is_empty() { String::new() } else { format!("?session={session}") };
            self.net.get(&format!("/api/usage{q}"), Tag::Usage);
        }
        let models = self.state["models"].as_array().cloned().unwrap_or_default();
        let label_of = |id: &str| models.iter().find(|m| sv(m, "id") == id).map(|m| short_label(sv(m, "label"))).unwrap_or_else(|| id.to_string());
        let t = ui.input(|i| i.time) as f32;
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            ui.add_space(6.0);
            egui::Frame::new().inner_margin(Margin::symmetric(28, 0)).show(ui, |ui| {
                ui.set_max_width(1100.0);
                ui.label(RichText::new("Dashboard").family(theme::bold()).size(24.0));
                ui.label(RichText::new("What every chat is doing, the files the work touched, and what you used. Ctrl+Shift+D opens it, Esc goes back.").size(12.5).color(theme::muted()));

                // -------------------------------------------------- now
                section(ui, "Now");
                let busy: Vec<usize> = (0..self.tabs.len()).filter(|&i| self.tabs[i].busy || self.tabs[i].helpers() > 0).collect();
                if busy.is_empty() {
                    ui.label(RichText::new("Nothing is running.").color(theme::muted()));
                }
                let mut go = None;
                for &i in &busy {
                    let tab = &self.tabs[i];
                    let doing = anim::of_tab(tab);
                    let resp = card(theme::raised())
                        .stroke(Stroke::new(1.0, theme::accent2().gamma_multiply(0.35)))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal(|ui| {
                                anim::show(ui, doing, 34.0, Color32::TRANSPARENT);
                                ui.vertical(|ui| {
                                    let title = crate::rtl::fit(ui, &tab.title, &egui::FontId::proportional(14.5), 520.0);
                                    ui.label(crate::rtl::rich(ui, RichText::new(title).size(14.5).strong()));
                                    let secs = tab.started.map(|s| s.elapsed().as_secs()).unwrap_or(0);
                                    let phase = if tab.phase.is_empty() { doing.label().to_string() } else { tab.phase.clone() };
                                    let helpers = tab.helpers();
                                    let helpers = if helpers > 0 { format!(" \u{00B7} {helpers} helper{}", if helpers == 1 { "" } else { "s" }) } else { String::new() };
                                    let speed = if tab.live.tps > 0.0 { format!(" \u{00B7} {:.0} tok/s \u{00B7} {} tokens", tab.live.tps, fmt_n(tab.live.output as f64)) } else { String::new() };
                                    ui.label(RichText::new(format!("{phase}\u{2026} {}:{:02} \u{00B7} {}{speed}{helpers}", secs / 60, secs % 60, label_of(&tab.model()))).size(12.5).color(theme::muted()));
                                });
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    if ui.button(RichText::new(format!("{}  Stop", ic::STOP)).family(theme::icons()).color(theme::DANGER)).clicked() {
                                        self.actions.push(Action::Stop(tab.local));
                                    }
                                    if ui.button("Open").clicked() {
                                        go = Some(i);
                                    }
                                });
                            });
                        });
                    let _ = resp;
                    ui.add_space(4.0);
                }
                if busy.len() > 1 && ui.button(RichText::new("Stop all").color(theme::DANGER)).clicked() {
                    self.actions.push(Action::KillAll);
                }
                if let Some(i) = go {
                    self.current = i;
                    self.page = Page::Chat;
                }
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(500));

                // -------------------------------------------------- latest activity
                section(ui, "Latest activity");
                let mut feed: Vec<(usize, &str, String, bool, bool)> = Vec::new();
                for (ti, tab) in self.tabs.iter().enumerate() {
                    for it in tab.items.iter().rev().take(40) {
                        if let Item::Tool { name, input, result, error, .. } = it {
                            let v: Value = serde_json::from_str(input).unwrap_or_else(|_| serde_json::json!({"command": input}));
                            feed.push((ti, name.as_str(), crate::chat::tool_summary(name, &v), result.is_none() && tab.busy, *error));
                        }
                        if feed.len() > 400 {
                            break;
                        }
                    }
                }
                if feed.is_empty() {
                    ui.label(RichText::new("No tools have run in the open chats yet.").color(theme::muted()));
                }
                egui::Frame::new().fill(theme::bg2()).corner_radius(CornerRadius::same(12)).inner_margin(Margin::same(10)).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    egui::ScrollArea::vertical().id_salt("dash-feed").max_height(260.0).show(ui, |ui| {
                        for (ti, name, summary, running, error) in feed.iter().take(60) {
                            ui.horizontal(|ui| {
                                let v: Value = Value::Null;
                                let a = if *error { anim::Activity::Failed } else if *running { anim::of_tool(name, &v) } else { anim::Activity::Done };
                                let (rect, _) = ui.allocate_exact_size(egui::vec2(18.0, 18.0), egui::Sense::hover());
                                if *running {
                                    anim::paint(ui.painter(), rect, anim::of_tool(name, &serde_json::json!({"command": summary})), t, Color32::TRANSPARENT);
                                } else {
                                    anim::paint(ui.painter(), rect, a, 0.9, Color32::TRANSPARENT);
                                }
                                ui.label(RichText::new(*name).size(12.5).strong());
                                let chat: String = self.tabs[*ti].title.chars().take(24).collect();
                                ui.label(RichText::new(format!("\u{00B7} {chat}")).size(11.5).color(theme::muted()));
                                ui.add(egui::Label::new(crate::rtl::rich(ui, RichText::new(crate::rtl::code(summary)).font(theme::mono(11.5)).color(theme::code_ink()))).truncate());
                            });
                        }
                    });
                });

                // -------------------------------------------------- files
                section(ui, "Files the work touched");
                let mut files: Vec<(String, &'static str, String)> = Vec::new();
                for tab in &self.tabs {
                    for (p, verb) in touched(&tab.items) {
                        if !files.iter().any(|f| f.0 == p) {
                            files.push((p, verb, tab.title.chars().take(24).collect()));
                        }
                    }
                }
                if files.is_empty() {
                    ui.label(RichText::new("No files written or edited in the open chats yet.").color(theme::muted()));
                }
                for (p, verb, chat) in files.iter().take(40) {
                    ui.horizontal(|ui| {
                        let exists = std::path::Path::new(p).exists();
                        let name = std::path::Path::new(p).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| p.clone());
                        ui.label(RichText::new(format!("{}  {name}", ic::FILE)).family(theme::icons()).size(13.0).color(if exists { theme::text() } else { theme::muted() }));
                        ui.label(RichText::new(format!("{verb} \u{00B7} {chat}")).size(11.5).color(theme::muted()));
                        if exists {
                            if ui.small_button("Open").on_hover_text(p).clicked() {
                                let _ = std::process::Command::new("explorer").arg(p).spawn();
                            }
                            if ui.small_button("Show in folder").clicked() {
                                let _ = std::process::Command::new("explorer").arg(format!("/select,{p}")).spawn();
                            }
                            if ui.small_button("Copy path").clicked() {
                                ui.ctx().copy_text(p.clone());
                            }
                        } else {
                            ui.label(RichText::new("(not there now)").size(11.5).color(theme::muted()));
                        }
                    });
                }

                // -------------------------------------------------- usage
                section(ui, "Tokens used");
                let u = self.usage.clone();
                if u.is_null() {
                    ui.label(RichText::new(if self.engine_ok { "Reading your session files\u{2026}" } else { "The engine is not running." }).color(theme::muted()));
                } else if let Some(err) = u["error"].as_str() {
                    ui.label(RichText::new(format!("Usage is not available: {err}")).color(theme::muted()));
                } else {
                    let compare = u["compare_with"].as_str().unwrap_or("Claude");
                    let p = &u["prices_per_mtok"];
                    ui.label(RichText::new(format!("Local models cost you $0. \u{201C}As {compare}\u{201D} prices the same tokens at ${}/M in, ${}/M out (an estimate).", p["in"], p["out"])).size(12.0).color(theme::muted()));
                    ui.add_space(6.0);
                    let names = [("session", "This chat"), ("today", "Today"), ("week", "This week"), ("month", "This month"), ("all", "All time")];
                    let cols = ((ui.available_width() / 260.0).floor() as usize).clamp(1, 5);
                    egui::Grid::new("usage-grid").spacing(egui::vec2(10.0, 10.0)).show(ui, |ui| {
                        let mut k = 0;
                        for (key, name) in names {
                            let x = &u["periods"][key];
                            if x.is_null() {
                                continue;
                            }
                            let n = |f: &str| x[f].as_f64().unwrap_or(0.0);
                            card(theme::raised()).show(ui, |ui| ui.vertical(|ui| {
                                ui.set_width(230.0);
                                ui.label(RichText::new(name).size(12.5).color(theme::muted()));
                                ui.label(RichText::new(fmt_n(n("total_tokens"))).size(22.0).family(theme::bold()));
                                ui.label(RichText::new(format!("{:.0} replies ({:.0} local) \u{00B7} {:.0} chats", n("replies"), n("local_replies"), n("sessions"))).size(11.5).color(theme::muted()));
                                ui.label(RichText::new(format!("in {} \u{00B7} out {}", fmt_n(n("input_tokens")), fmt_n(n("output_tokens")))).size(11.5).color(theme::muted()));
                                ui.label(RichText::new(format!("cache {} read \u{00B7} {} write", fmt_n(n("cache_read_tokens")), fmt_n(n("cache_write_tokens")))).size(11.5).color(theme::muted()));
                                ui.label(RichText::new(format!("as {compare}: ${:.2}", n("claude_cost_usd"))).size(12.0).color(theme::accent()));
                            }));
                            k += 1;
                            if k % cols == 0 {
                                ui.end_row();
                            }
                        }
                    });
                }
                ui.add_space(20.0);
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_read_short() {
        assert_eq!(fmt_n(950.0), "950");
        assert_eq!(fmt_n(34_500.0), "34.5k");
        assert_eq!(fmt_n(1_250_000.0), "1.2M");
    }

    #[test]
    fn touched_files_are_listed_once_newest_first() {
        let tool = |name: &str, p: &str| Item::Tool { id: String::new(), name: name.into(), input: format!(r#"{{"file_path":"{p}"}}"#), result: Some(String::new()), error: false, agent: false };
        let items = vec![tool("Write", "a.rs"), tool("Read", "b.rs"), tool("Edit", "a.rs"), tool("Edit", "c.rs")];
        let t = touched(&items);
        assert_eq!(t, vec![("c.rs".to_string(), "edited"), ("a.rs".to_string(), "edited")]);
    }
}
