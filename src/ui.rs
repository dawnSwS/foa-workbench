use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::Duration;

use eframe::egui::{self, RichText, Stroke};

use crate::model::{BankReport, Field, FieldKind, FIELDS};
use crate::scan::{self, ScanResult};
use crate::theme::{self, Palette, ThemeMode};
use crate::{bank, edit_policy, paths, replay};

#[path = "replay_ui.rs"]
mod replay_ui;

enum LoadedData {
    Banks(ScanResult),
    Replay(Box<replay::ReplayReport>),
}

type ScanMessage = Result<LoadedData, String>;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum WorkspaceMode {
    #[default]
    Bank,
    Replay,
}

#[derive(Clone, Copy, Debug, Default, Hash, PartialEq, Eq)]
enum Tab {
    #[default]
    Overview,
    RoleBans,
    Fields,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ActiveModal {
    Issues,
    Scan,
    Diff,
}

#[derive(Default)]
pub struct Viewer {
    mode: WorkspaceMode,
    root: String,
    target: String,
    data: ScanResult,
    replay: Option<replay::ReplayReport>,
    replay_player: Option<usize>,
    replay_page: replay_ui::Page,
    account: Option<usize>,
    report: Option<usize>,
    tab: Tab,
    filter: String,
    group: Option<FieldKind>,
    changed_only: bool,
    show_raw_keys: bool,
    worker: Option<Receiver<ScanMessage>>,
    status: String,
    error: Option<String>,
    active_modal: Option<ActiveModal>,
    #[cfg(not(feature = "role-ban-only"))]
    preset_preview: Option<crate::alien_preset::Preset>,
    edit: Option<EditDraft>,
    confirmation: Option<Confirmation>,
    allow_close: bool,
}

impl Viewer {
    pub fn new(context: &egui::Context) -> Self {
        let default = paths::default_root();
        let mut viewer = Self {
            root: default
                .as_ref()
                .map_or_else(String::new, |path| path.display().to_string()),
            target: "RR.SC2Bank".into(),
            show_raw_keys: true,
            status: "准备就绪 · 支持直接拖入录像 (.SC2Replay)、存档 (.SC2Bank) 或目录".into(),
            ..Self::default()
        };
        if let Some(path) = default.filter(|path| path.is_dir()) {
            viewer.start(path, context);
        }
        viewer
    }

    fn start(&mut self, root: PathBuf, context: &egui::Context) {
        let is_replay = root
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("SC2Replay"));
        if !is_replay && self.has_unsaved_changes() {
            self.error = Some("切换或重新扫描存档前，请先保存或放弃当前修改。".into());
            return;
        }
        let (sender, receiver) = mpsc::channel();
        let target = self.target.clone();
        let repaint = context.clone();
        let task = std::thread::Builder::new()
            .name("foa-loader".into())
            .spawn(move || {
                let result = if is_replay {
                    replay::parse_file(&root)
                        .map(Box::new)
                        .map(LoadedData::Replay)
                } else {
                    scan::run(&root, &target).map(LoadedData::Banks)
                };
                let _ = sender.send(result);
                repaint.request_repaint();
            });
        match task {
            Ok(_) => {
                self.worker = Some(receiver);
                self.error = None;
                self.status = if is_replay {
                    "正在解析录像文件…".into()
                } else {
                    "正在扫描本地存档…".into()
                };
            }
            Err(error) => self.error = Some(format!("无法启动读取任务：{error}")),
        }
    }

    fn scan_input(&mut self, context: &egui::Context) {
        match paths::expand_input(&self.root) {
            Ok(path) => {
                self.active_modal = None;
                self.start(path, context);
            }
            Err(error) => self.error = Some(error),
        }
    }

    fn poll(&mut self) {
        let message = self
            .worker
            .as_ref()
            .and_then(|rx| match rx.try_recv() {
                Ok(result) => Some(result),
                Err(TryRecvError::Empty) => None,
                Err(TryRecvError::Disconnected) => Some(Err("读取任务异常结束，请重试。".into())),
            });
        let Some(message) = message else { return };
        self.worker = None;
        match message {
            Ok(LoadedData::Banks(data)) => self.apply_loaded_banks(data),
            Ok(LoadedData::Replay(data)) => {
                self.status = format!(
                    "录像已载入 · {} 名玩家 / {} 次 Bank 同步 / {} 个提示",
                    data.players.len(),
                    data.players.iter().map(|p| p.banks.len()).sum::<usize>(),
                    data.warnings.len()
                );
                self.replay = Some(*data);
                self.replay_player = None;
                self.replay_page = replay_ui::Page::AlienSelection;
                self.mode = WorkspaceMode::Replay;
            }
            Err(error) => {
                self.status = "读取未完成".into();
                self.error = Some(error);
            }
        }
    }

    fn apply_loaded_banks(&mut self, data: ScanResult) {
        self.status = format!(
            "已扫描 {} 个账号 · {} 份可读存档 · {} 个提示",
            data.accounts.len(),
            data.reports.len(),
            data.issues.len()
        );
        self.report = (!data.reports.is_empty()).then_some(0);
        self.account = self
            .report
            .and_then(|idx| data.reports.get(idx))
            .and_then(|rep| {
                data.accounts
                    .iter()
                    .position(|acc| acc.banks.iter().any(|b| b.path == rep.path))
            })
            .or_else(|| (!data.accounts.is_empty()).then_some(0));
        self.data = data;
        self.edit = None;
        self.sync_live_draft();
        self.mode = WorkspaceMode::Bank;
    }

    fn sync_live_draft(&mut self) {
        if self.edit.is_some() {
            return;
        }
        if let Some(report) = self.current_report() {
            if !report.source_text.is_empty() {
                self.edit = Some(EditDraft::from_report(report));
            }
        }
    }

    fn current_report(&self) -> Option<&BankReport> {
        self.report.and_then(|index| self.data.reports.get(index))
    }

    fn has_unsaved_changes(&self) -> bool {
        self.edit
            .as_ref()
            .zip(self.current_report())
            .is_some_and(|(draft, report)| draft.changed_count(report) > 0)
    }

    fn pick_file(&mut self, extension: &str, context: &egui::Context) {
        let mut dialog = rfd::FileDialog::new().add_filter(extension, &[extension]);
        if extension.eq_ignore_ascii_case("SC2Replay") {
            let current = paths::expand_input(&self.root).ok();
            let default = paths::default_root();
            if let Some(dir) = paths::replay_start_directory(current.as_deref(), default.as_deref()) {
                dialog = dialog.set_directory(dir);
            }
        }
        if let Some(path) = dialog.pick_file() {
            self.root = path.display().to_string();
            self.start(path, context);
        }
    }

    fn pick_folder(&mut self, context: &egui::Context) {
        if let Some(path) = rfd::FileDialog::new().pick_folder() {
            self.root = path.display().to_string();
            self.start(path, context);
        }
    }

    fn select_report(&mut self, index: usize) {
        if self.report == Some(index) {
            return;
        }
        if self.has_unsaved_changes() {
            self.error = Some("切换存档前请先保存或放弃当前修改。".into());
            return;
        }
        self.report = Some(index);
        self.account = self.data.reports.get(index).and_then(|rep| {
            self.data
                .accounts
                .iter()
                .position(|acc| acc.banks.iter().any(|b| b.path == rep.path))
        });
        self.edit = None;
        self.filter.clear();
        self.group = None;
        self.changed_only = false;
        self.error = None;
        self.sync_live_draft();
    }
}

impl Viewer {
    pub(super) fn show(&mut self, ui: &mut egui::Ui) {
        let context = ui.ctx().clone();
        self.poll();
        if self.worker.is_some() {
            context.request_repaint_after(Duration::from_millis(100));
        }
        self.handle_close_guard(&context);
        self.handle_dropped_files(&context);

        let pal = theme::palette(&context);
        self.command_header(ui, pal, &context);
        self.footer_bars(ui, pal);

        let mut action = None;
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(pal.bg).inner_margin(egui::vec2(20.0, 14.0)))
            .show(ui, |ui| {
                if self.worker.is_some() {
                    loading_view(ui, pal);
                } else {
                    match self.mode {
                        WorkspaceMode::Bank => action = self.bank_workspace(ui, pal, &context),
                        WorkspaceMode::Replay => self.replay_workspace(ui, pal, &context),
                    }
                }
            });

        if let Some(act) = action {
            self.handle_action(act);
        }
        self.render_modals(&context, pal);
    }

    fn handle_close_guard(&mut self, context: &egui::Context) {
        if !self.allow_close
            && context.input(|i| i.viewport().close_requested())
            && self.has_unsaved_changes()
        {
            context.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.confirmation = Some(Confirmation::Close);
        }
    }

    fn handle_dropped_files(&mut self, context: &egui::Context) {
        if self.worker.is_some() {
            return;
        }
        let dropped = context.input(|i| i.raw.dropped_files.first().map(|f| f.path().to_path_buf()));
        if let Some(path) = dropped {
            self.root = path.display().to_string();
            self.start(path, context);
        }
    }

    fn command_header(&mut self, ui: &mut egui::Ui, pal: Palette, context: &egui::Context) {
        egui::Panel::top("command_header")
            .frame(
                egui::Frame::NONE
                    .fill(pal.surface)
                    .stroke(Stroke::new(1.0, pal.border))
                    .inner_margin(egui::vec2(18.0, 10.0)),
            )
            .show(ui, |ui| {
                theme::compact_controls(ui);
                ui.horizontal(|ui| {
                    theme::emblem(ui, pal);
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 0.0;
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("缄默之陨").size(15.5).strong());
                            theme::pill(
                                ui,
                                if edit_policy::ROLE_BAN_ONLY { "普通版" } else { "完整版" },
                                if edit_policy::ROLE_BAN_ONLY { pal.amber } else { pal.accent },
                            );
                        });
                        ui.label(
                            theme::muted(pal, concat!("FOA Workbench v", env!("CARGO_PKG_VERSION")))
                                .size(11.0),
                        );
                    });

                    ui.add_space(18.0);
                    egui::Frame::NONE
                        .fill(pal.bg)
                        .stroke(Stroke::new(1.0, pal.border))
                        .corner_radius(10)
                        .inner_margin(3)
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                let bank_label = if self.has_unsaved_changes() {
                                    "本地存档 ●"
                                } else {
                                    "本地存档"
                                };
                                if theme::segmented_button(
                                    ui,
                                    pal,
                                    self.mode == WorkspaceMode::Bank,
                                    bank_label,
                                )
                                .clicked()
                                {
                                    self.mode = WorkspaceMode::Bank;
                                }
                                if theme::segmented_button(
                                    ui,
                                    pal,
                                    self.mode == WorkspaceMode::Replay,
                                    "录像复盘",
                                )
                                .clicked()
                                {
                                    self.mode = WorkspaceMode::Replay;
                                }
                            });
                        });

                    self.header_right_controls(ui, context);
                });
            });
    }

    fn header_right_controls(&mut self, ui: &mut egui::Ui, context: &egui::Context) {
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let current_mode = theme::mode(context);
            let theme_label = match current_mode {
                ThemeMode::Dark => "浅色",
                ThemeMode::Light => "暗色",
            };
            if ui.button(theme_label).clicked() {
                let next = match current_mode {
                    ThemeMode::Dark => ThemeMode::Light,
                    ThemeMode::Light => ThemeMode::Dark,
                };
                theme::apply(context, next);
            }
            ui.menu_button("缩放", |ui| {
                for (scale, label) in [(1.0, "100% 标准"), (1.15, "115% 放大"), (1.3, "130% 更大")] {
                    if ui
                        .selectable_label((context.zoom_factor() - scale).abs() < 0.01, label)
                        .clicked()
                    {
                        context.set_zoom_factor(scale);
                        ui.close();
                    }
                }
            });
            ui.add_enabled_ui(self.worker.is_none(), |ui| {
                ui.menu_button("打开 / 导入…", |ui| {
                    if ui.button("分析录像 (.SC2Replay)…").clicked() {
                        ui.close();
                        self.pick_file("SC2Replay", context);
                    }
                    if ui.button("打开本地存档 (.SC2Bank)…").clicked() {
                        ui.close();
                        self.pick_file("SC2Bank", context);
                    }
                    if ui.button("扫描存档目录…").clicked() {
                        ui.close();
                        self.pick_folder(context);
                    }
                    ui.separator();
                    if ui.button("手动路径与扫描设置…").clicked() {
                        ui.close();
                        self.active_modal = Some(ActiveModal::Scan);
                    }
                });
            });
        });
    }

    fn footer_bars(&mut self, ui: &mut egui::Ui, pal: Palette) {
        if self.mode == WorkspaceMode::Bank && self.has_unsaved_changes() {
            self.floating_save_bar(ui, pal);
        }
        egui::Panel::bottom("status_bar")
            .frame(
                egui::Frame::NONE
                    .fill(pal.surface)
                    .stroke(Stroke::new(1.0, pal.border))
                    .inner_margin(egui::vec2(18.0, 5.0)),
            )
            .show(ui, |ui| {
                theme::compact_controls(ui);
                ui.horizontal(|ui| {
                    if self.worker.is_some() {
                        ui.spinner();
                    }
                    if !self.data.issues.is_empty()
                        && ui
                            .small_button(format!("扫描提示 · {}", self.data.issues.len()))
                            .clicked()
                    {
                        self.active_modal = Some(ActiveModal::Issues);
                    }
                    let (msg, color) = self
                        .error
                        .as_ref()
                        .map_or((&self.status, pal.muted), |err| (err, pal.danger));
                    ui.add(egui::Label::new(RichText::new(msg).color(color).size(11.5)).truncate())
                        .on_hover_text(msg);
                });
            });
    }

    fn floating_save_bar(&mut self, ui: &mut egui::Ui, pal: Palette) {
        let Some((changes, valid)) = self
            .edit
            .as_ref()
            .zip(self.current_report())
            .map(|(draft, report)| (draft.changed_count(report), draft.parsed(report).is_ok()))
        else {
            return;
        };
        let mut act = None;
        egui::Panel::bottom("save_bar")
            .frame(
                egui::Frame::NONE
                    .fill(pal.card)
                    .stroke(Stroke::new(1.2, pal.amber))
                    .inner_margin(egui::vec2(18.0, 9.0)),
            )
            .show(ui, |ui| {
                theme::compact_controls(ui);
                ui.horizontal(|ui| {
                    theme::pill(ui, &format!("已修改 {changes} 项待保存"), pal.amber);
                    ui.label(theme::muted(pal, "保存原存档前将自动创建备份文件").size(12.0));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .add_enabled(valid && changes > 0, theme::primary_button(pal, "保存原存档"))
                            .clicked()
                        {
                            act = Some(EditAction::Save);
                        }
                        if ui.add_enabled(valid, egui::Button::new("另存为…")).clicked() {
                            act = Some(EditAction::SaveAs);
                        }
                        if ui.button("放弃").clicked() {
                            act = Some(EditAction::Discard);
                        }
                        if ui.button("查看改动").clicked() {
                            self.active_modal = Some(ActiveModal::Diff);
                        }
                    });
                });
            });
        if let Some(a) = act {
            self.handle_action(a);
        }
    }

    fn bank_workspace(
        &mut self,
        ui: &mut egui::Ui,
        pal: Palette,
        context: &egui::Context,
    ) -> Option<EditAction> {
        if self.data.reports.is_empty() {
            self.empty_bank_view(ui, pal, context);
            return None;
        }
        self.sync_live_draft();
        self.bank_top_strip(ui, pal);
        ui.add_space(10.0);

        let report = self.current_report()?.clone();
        let mut action = None;
        egui::ScrollArea::vertical()
            .id_salt(("bank_scroll_v2", &report.path, self.tab))
            .auto_shrink([false, false])
            .show(ui, |ui| match self.tab {
                Tab::Overview => {
                    action = overview_tab(ui, pal, &report, self.edit.as_mut());
                }
                Tab::RoleBans => {
                    role_bans_tab(ui, pal, &report, self.edit.as_mut());
                }
                Tab::Fields => {
                    fields_tab(
                        ui,
                        pal,
                        &report,
                        &mut self.filter,
                        &mut self.group,
                        &mut self.changed_only,
                        &mut self.show_raw_keys,
                        self.edit.as_mut(),
                    );
                }
            });
        action
    }

    fn bank_top_strip(&mut self, ui: &mut egui::Ui, pal: Palette) {
        let mut chosen = None;
        let banned_count = self
            .edit
            .as_ref()
            .map_or(0, count_effective_bans);
        theme::surface_frame(pal)
            .inner_margin(egui::vec2(14.0, 10.0))
            .show(ui, |ui| {
                theme::compact_controls(ui);
                ui.horizontal_wrapped(|ui| {
                    ui.label(theme::muted(pal, "存档:").size(12.0));
                    for (idx, rep) in self.data.reports.iter().enumerate() {
                        let name = rep
                            .player_name
                            .as_deref()
                            .filter(|n| !n.is_empty())
                            .unwrap_or(&rep.account_id);
                        let label = format!("{} · {name}", scan::server_name(rep.server_id));
                        if theme::segmented_button(ui, pal, self.report == Some(idx), &label)
                            .on_hover_text(rep.path.display().to_string())
                            .clicked()
                        {
                            chosen = Some(idx);
                        }
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let ban_label = format!("角色限制 ({banned_count})");
                        for (tab, label) in [
                            (Tab::Fields, "全部字段"),
                            (Tab::RoleBans, ban_label.as_str()),
                            (Tab::Overview, "总览与身份"),
                        ] {
                            if theme::segmented_button(ui, pal, self.tab == tab, label).clicked() {
                                self.tab = tab;
                            }
                        }
                    });
                });
            });
        if let Some(idx) = chosen {
            self.select_report(idx);
        }
    }

    fn empty_bank_view(&mut self, ui: &mut egui::Ui, pal: Palette, context: &egui::Context) {
        ui.add_space(40.0);
        theme::surface_frame(pal).inner_margin(24).show(ui, |ui| {
            ui.set_max_width(640.0);
            ui.label(RichText::new("未检测到本地存档").size(20.0).strong());
            ui.add_space(4.0);
            ui.label(theme::muted(
                pal,
                "可直接将 RR.SC2Bank 存档文件、Accounts 目录或 .SC2Replay 录像拖入窗口，或点击下方按钮打开。",
            ));
            ui.add_space(16.0);
            ui.horizontal_wrapped(|ui| {
                if ui.add(theme::primary_button(pal, "选择存档目录…")).clicked() {
                    self.pick_folder(context);
                }
                if ui.button("打开单个存档…").clicked() {
                    self.pick_file("SC2Bank", context);
                }
                if ui.button("分析录像 (.SC2Replay)…").clicked() {
                    self.pick_file("SC2Replay", context);
                }
                if ui.button("手动输入路径…").clicked() {
                    self.active_modal = Some(ActiveModal::Scan);
                }
            });
        });
    }

    fn replay_workspace(&mut self, ui: &mut egui::Ui, pal: Palette, context: &egui::Context) {
        if let Some(replay) = self.replay.as_mut() {
            replay_ui::view(
                ui,
                replay,
                &mut self.replay_page,
                &mut self.replay_player,
                &mut self.tab,
                &mut self.filter,
                &mut self.group,
            );
        } else {
            ui.add_space(40.0);
            theme::surface_frame(pal).inner_margin(24).show(ui, |ui| {
                ui.set_max_width(600.0);
                ui.label(RichText::new("录像复盘工作区").size(20.0).strong());
                ui.add_space(4.0);
                ui.label(theme::muted(
                    pal,
                    "打开或拖入任意 .SC2Replay 录像，查看全房玩家存档快照与异形选人规则区间复盘。",
                ));
                ui.add_space(16.0);
                if ui.add(theme::primary_button(pal, "打开录像 (.SC2Replay)…")).clicked() {
                    self.pick_file("SC2Replay", context);
                }
            });
        }
    }
}

impl eframe::App for Viewer {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.show(ui);
    }
}

fn loading_view(ui: &mut egui::Ui, pal: Palette) {
    ui.vertical_centered(|ui| {
        ui.add_space(120.0);
        ui.spinner();
        ui.add_space(8.0);
        ui.label(RichText::new("正在读取文件…").size(18.0).strong());
        ui.label(theme::muted(pal, "完成后自动进入工作区"));
    });
}

// =========================================================================
// BANK OVERVIEW TAB (Hero Identity + KPIs + Faction Bars + Role Matrix)
// =========================================================================
fn overview_tab(
    ui: &mut egui::Ui,
    pal: Palette,
    report: &BankReport,
    draft: Option<&mut EditDraft>,
) -> Option<EditAction> {
    let mut action = None;
    let wide = ui.available_width() >= 860.0;
    if wide {
        ui.columns(2, |cols| {
            if let Some(left) = cols.first_mut() {
                identity_card(left, pal, report, draft);
            }
            if let Some(right) = cols.get_mut(1) {
                action = preset_banner_card(right, pal, report);
            }
        });
    } else {
        identity_card(ui, pal, report, draft);
        ui.add_space(10.0);
        action = preset_banner_card(ui, pal, report);
    }
    ui.add_space(12.0);
    readonly_overview(ui, pal, report);
    action
}

fn identity_card(
    ui: &mut egui::Ui,
    pal: Palette,
    report: &BankReport,
    draft: Option<&mut EditDraft>,
) {
    theme::surface_frame(pal).inner_margin(16).show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        ui.horizontal_wrapped(|ui| {
            theme::pill(ui, &scan::server_name(report.server_id), pal.accent);
            theme::pill(ui, &format!("Bank v{}", report.bank_version), pal.muted);
            let sig_text = if report.signature_present {
                "含签名 · 保存后移除"
            } else {
                "无签名"
            };
            theme::pill(
                ui,
                sig_text,
                if report.signature_present { pal.amber } else { pal.muted },
            );
        });
        ui.add_space(8.0);
        if let Some(draft) = draft {
            inline_name_editor(ui, pal, report, draft);
        } else {
            let name = report
                .player_name
                .as_deref()
                .filter(|n| !n.is_empty())
                .unwrap_or("未设置局内名字");
            ui.label(RichText::new(name).size(20.0).strong());
        }
        ui.add_space(6.0);
        ui.label(
            theme::muted(
                pal,
                format!(
                    "账号 {} · player_id {} · {}",
                    report.account_id,
                    metric(report, "player_id"),
                    report.path.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned())
                ),
            )
            .monospace()
            .size(11.5),
        );
    });
}

fn inline_name_editor(
    ui: &mut egui::Ui,
    pal: Palette,
    report: &BankReport,
    draft: &mut EditDraft,
) {
    ui.label(theme::muted(pal, "局内自定义名字（直接编辑 · 需 3–17 UTF-8 字节）").size(11.5));
    let original = report.player_name.as_deref().unwrap_or("");
    let bytes = draft.player_name.len();
    let valid = (3..=17).contains(&bytes) && bank::validate_player_name(&draft.player_name).is_ok();
    ui.horizontal(|ui| {
        ui.add(
            egui::TextEdit::singleline(&mut draft.player_name)
                .desired_width((ui.available_width() - 150.0).clamp(150.0, 260.0))
                .hint_text("输入局内自定义名…"),
        );
        theme::pill(
            ui,
            &format!("{bytes} / 17 B"),
            if valid { pal.emerald } else { pal.danger },
        );
        if draft.player_name != original && ui.small_button("还原").clicked() {
            original.clone_into(&mut draft.player_name);
        }
    });
    if let Some(err) = draft.name_error(report) {
        ui.colored_label(pal.amber, RichText::new(err).size(11.5));
    }
}

fn preset_banner_card(ui: &mut egui::Ui, pal: Palette, report: &BankReport) -> Option<EditAction> {
    #[allow(unused_mut)]
    let mut action = None;
    theme::accent_frame(pal).inner_margin(16).show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        #[cfg(not(feature = "role-ban-only"))]
        {
            let avail = crate::alien_preset::availability(report);
            ui.horizontal(|ui| {
                ui.label(RichText::new(crate::alien_preset::LABEL).size(15.0).strong().color(pal.accent));
                theme::pill(
                    ui,
                    if avail.is_ok() { "可用" } else { "不可用" },
                    if avail.is_ok() { pal.emerald } else { pal.amber },
                );
            });
            ui.add_space(4.0);
            ui.label(
                theme::muted(
                    pal,
                    "自动校准 HMMR 9999 / AMMR 1650，补齐场次与职位保护阈值（≥9局 / 主宰≥5胜 / 职位≥3次）并清除禁选与扣分标记。",
                )
                .size(12.0),
            );
            ui.add_space(10.0);
            let btn = ui.add_enabled(avail.is_ok(), theme::primary_button(pal, "预览并应用预设"));
            if let Err(reason) = avail {
                btn.on_disabled_hover_text(reason);
            } else if btn.clicked() {
                action = Some(EditAction::PreviewPreset);
            }
        }
        #[cfg(feature = "role-ban-only")]
        {
            let _ = report;
            ui.label(RichText::new("普通版编辑策略").size(15.0).strong().color(pal.amber));
            ui.add_space(4.0);
            ui.label(
                theme::muted(
                    pal,
                    "当前版本允许直接修改局内自定义名字与角色限制 (Role Ban)，其余统计与 MMR 字段保持只读保护。",
                )
                .size(12.0),
            );
        }
    });
    action
}

pub(super) fn readonly_overview(ui: &mut egui::Ui, pal: Palette, report: &BankReport) {
    let played = report.metric("lv_statsGamesPlayed").unwrap_or(0);
    let won = report.metric("lv_statsGamesWon").unwrap_or(0);
    let wr = ratio_f32(won, played);
    let hmmr = report.metric("lv_alienSelectionHMMR").unwrap_or(0);
    let ammr = report.metric("lv_alienSelectionAMMR").unwrap_or(0);
    let host_wins = report.metric("lv_statsGamesWonHost").unwrap_or(0);
    let killed = metric(report, "lv_statsAliensKilled");
    let left = metric(report, "lv_statsGamesLeft");

    let kpis = [
        ("累计胜率", win_rate(report), format!("{won} 胜 / {played} 局"), pal.accent, Some(wr)),
        ("HMMR · 人类评分", hmmr.to_string(), "区间 100–3000".into(), pal.cyan, Some(ratio_f32(hmmr, 3000))),
        (
            "AMMR · 异形评分",
            ammr.to_string(),
            if host_wins >= 5 { format!("主宰 {host_wins} 胜 · 生效") } else { format!("主宰 {host_wins}/5 胜") },
            pal.danger,
            Some(ratio_f32(ammr, 3000)),
        ),
        ("异形击杀 / 秒退", killed, format!("秒退 {left} 次"), pal.violet, None),
    ];

    let cols_n = if ui.available_width() >= 820.0 { 4 } else { 2 };
    for row in kpis.chunks(cols_n) {
        ui.columns(cols_n, |cols| {
            for (col, (label, val, cap, accent, prog)) in cols.iter_mut().zip(row) {
                theme::kpi_card(col, pal, label, val, cap, *accent, *prog);
            }
        });
        ui.add_space(8.0);
    }

    ui.add_space(4.0);
    if ui.available_width() >= 820.0 {
        ui.columns(2, |cols| {
            if let Some(left_col) = cols.first_mut() {
                faction_and_flags_card(left_col, pal, report);
            }
            if let Some(right_col) = cols.get_mut(1) {
                role_mastery_card(right_col, pal, report);
            }
        });
    } else {
        faction_and_flags_card(ui, pal, report);
        ui.add_space(10.0);
        role_mastery_card(ui, pal, report);
    }
}

fn faction_and_flags_card(ui: &mut egui::Ui, pal: Palette, report: &BankReport) {
    theme::surface_frame(pal).inner_margin(16).show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        ui.strong("阵营胜场分布");
        ui.add_space(8.0);
        let rows = [
            ("人类阵营胜利", report.metric("lv_statsGamesWonHuman").unwrap_or(0), pal.cyan),
            ("异形主宰胜利", report.metric("lv_statsGamesWonHost").unwrap_or(0), pal.danger),
            ("异形子代胜利", report.metric("lv_statsGamesWonSpawn").unwrap_or(0), pal.amber),
            ("指导角色胜利", report.metric("lv_statsGamesWonAdvisor").unwrap_or(0), pal.violet),
        ];
        let max_v = rows.iter().map(|(_, v, _)| *v).max().unwrap_or(1).max(1);
        for (label, val, color) in rows {
            ui.horizontal(|ui| {
                ui.label(theme::muted(pal, label).size(12.5));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(RichText::new(val.to_string()).monospace().strong().size(13.0));
                });
            });
            theme::progress_bar(ui, pal, ratio_f32(val, max_v), color, 5.0);
            ui.add_space(5.0);
        }

        ui.add_space(8.0);
        ui.strong("行为与信用标记");
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            for (key, label) in [
                ("lv_modBan", "整局封禁"),
                ("lv_modAlienBan", "禁止竞选异形"),
                ("lv_modHostBan", "异形主宰限制"),
                ("lv_modLeftLastGame", "上局退出 (-100)"),
                ("lv_flagSpawnDepriortized", "降优先级 (-25)"),
                ("lv_modTKScoreReset", "MMR重置标记"),
            ] {
                let on = report.metric(key).unwrap_or(0) > 0;
                theme::pill(ui, label, if on { pal.amber } else { pal.muted });
            }
        });
    });
}

fn role_mastery_card(ui: &mut egui::Ui, pal: Palette, report: &BankReport) {
    let roles = [
        (1, "舰长"), (2, "副官"), (3, "武器官"), (4, "机械师"),
        (5, "工程师"), (6, "技术官"), (7, "医生"), (8, "安全主管"),
        (9, "飞行员"), (10, "生物学家"), (11, "列兵"),
    ];
    let cleared = roles
        .iter()
        .filter(|(id, _)| report.metric(&format!("lv_statsGamesPlayedAsRole[{id}]")).unwrap_or(0) >= 3)
        .count();
    theme::surface_frame(pal).inner_margin(16).show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.strong("职位出场与新职位保护");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                theme::pill(ui, &format!("已达标 {cleared} / 11"), pal.accent);
            });
        });
        ui.label(theme::muted(pal, "存档出场 ≥ 3 次（计入本局 ≥ 4 次）即解除新职位保护").size(11.5));
        ui.add_space(8.0);
        for chunk in roles.chunks(3) {
            ui.columns(3, |cols| {
                for (col, (id, name)) in cols.iter_mut().zip(chunk) {
                    let count = report
                        .metric(&format!("lv_statsGamesPlayedAsRole[{id}]"))
                        .unwrap_or(0);
                    let ok = count >= 3;
                    theme::card_frame(pal)
                        .stroke(Stroke::new(
                            1.0,
                            if ok { pal.border } else { pal.amber.gamma_multiply(0.55) },
                        ))
                        .inner_margin(8)
                        .show(col, |ui| {
                            ui.set_min_width(ui.available_width());
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(*name).size(12.5).strong());
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    ui.label(
                                        RichText::new(format!("{count}/3"))
                                            .monospace()
                                            .size(12.0)
                                            .color(if ok { pal.emerald } else { pal.amber }),
                                    );
                                });
                            });
                        });
                }
            });
            ui.add_space(4.0);
        }
    });
}

// =========================================================================
// ROLE BANS TAB (Direct-Click Matrix)
// =========================================================================
fn role_bans_tab(
    ui: &mut egui::Ui,
    pal: Palette,
    report: &BankReport,
    mut draft: Option<&mut EditDraft>,
) {
    theme::surface_frame(pal).inner_margin(14).show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        ui.horizontal_wrapped(|ui| {
            ui.strong("开局职位排除矩阵 (Role Ban)");
            ui.label(theme::muted(pal, "点击任意卡片直接切换排除状态 · 角色 1–10 生效").size(12.0));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if let Some(draft_ref) = draft.as_deref_mut() {
                    if ui.button("全部取消排除").clicked() {
                        for id in 1..=10 {
                            draft_ref
                                .values
                                .insert(format!("lv_modRoleBan[{id}]"), "0".into());
                        }
                    }
                }
            });
        });
    });
    ui.add_space(10.0);
    if report.bank_version < 3 {
        ui.colored_label(pal.amber, "Bank v0–v2 不含角色 Ban 位，无法设置角色排除。");
        return;
    }
    let effective: Vec<_> = FIELDS
        .iter()
        .filter(|f| edit_policy::is_role_ban(f.key) && !f.key.ends_with("[11]") && !f.key.ends_with("[12]"))
        .filter_map(|f| report.fields.get(f.key).map(|v| (f, *v)))
        .collect();
    let cols_n = if ui.available_width() >= 900.0 { 5 } else { 3 };
    for chunk in effective.chunks(cols_n) {
        ui.columns(cols_n, |cols| {
            for (col, (field, orig)) in cols.iter_mut().zip(chunk) {
                role_ban_card(col, pal, field, *orig, draft.as_deref_mut());
            }
        });
        ui.add_space(6.0);
    }

    let special: Vec<_> = FIELDS
        .iter()
        .filter(|f| f.key.ends_with("lv_modRoleBan[11]") || f.key.ends_with("lv_modRoleBan[12]"))
        .filter_map(|f| report.fields.get(f.key).map(|v| (f, *v)))
        .collect();
    if !special.is_empty() {
        ui.add_space(10.0);
        theme::card_frame(pal).inner_margin(12).show(ui, |ui| {
            ui.label(theme::muted(pal, "不受本组排除位影响的特殊槽位（列兵 11 / 预留 12）").size(12.0));
            ui.add_space(6.0);
            ui.columns(2, |cols| {
                for (col, (field, orig)) in cols.iter_mut().zip(&special) {
                    role_ban_card(col, pal, field, *orig, draft.as_deref_mut());
                }
            });
        });
    }
}

fn role_ban_card(
    ui: &mut egui::Ui,
    pal: Palette,
    field: &Field,
    original: u64,
    draft: Option<&mut EditDraft>,
) {
    let editable = draft.and_then(|d| d.values.get_mut(field.key));
    let current = editable.as_deref().map_or(original, |s| u64::from(s == "1"));
    let banned = current == 1;
    let dirty = current != original;

    let frame = egui::Frame::NONE
        .fill(if banned { pal.amber.gamma_multiply(0.12) } else { pal.surface })
        .stroke(Stroke::new(
            1.2,
            if banned { pal.amber } else { pal.border },
        ))
        .corner_radius(10)
        .inner_margin(12);

    let resp = frame
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.add(egui::Label::new(RichText::new(field.label).strong().size(13.5)).truncate());
                if dirty {
                    ui.label(RichText::new("●").color(pal.amber).size(11.0));
                }
            });
            ui.add_space(6.0);
            theme::pill(
                ui,
                if banned { "已排除 (Ban)" } else { "允许分配" },
                if banned { pal.amber } else { pal.muted },
            );
        })
        .response
        .interact(egui::Sense::click());

    if let Some(input) = editable {
        if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
            *input = if banned { "0".into() } else { "1".into() };
        }
    }
}

// =========================================================================
// ALL FIELDS TAB
// =========================================================================
#[allow(clippy::too_many_arguments)]
fn fields_tab(
    ui: &mut egui::Ui,
    pal: Palette,
    report: &BankReport,
    filter: &mut String,
    group: &mut Option<FieldKind>,
    changed_only: &mut bool,
    show_raw_keys: &mut bool,
    draft: Option<&mut EditDraft>,
) {
    theme::surface_frame(pal).inner_margin(12).show(ui, |ui| {
        theme::compact_controls(ui);
        ui.horizontal_wrapped(|ui| {
            ui.add(
                egui::TextEdit::singleline(filter)
                    .hint_text("搜索中文名称或原始键 (lv_*)…")
                    .desired_width(240.0),
            );
            for (kind, label) in [
                (None, "全部"),
                (Some(FieldKind::Statistic), "统计"),
                (Some(FieldKind::Flag), "标记"),
                (Some(FieldKind::Role), "角色"),
                (Some(FieldKind::Identity), "身份"),
            ] {
                if theme::segmented_button(ui, pal, *group == kind, label).clicked() {
                    *group = kind;
                }
            }
            ui.checkbox(changed_only, "仅看已修改");
            ui.checkbox(show_raw_keys, "显示原始键");
        });
    });
    ui.add_space(8.0);
    fields_table(ui, pal, report, filter, *group, *changed_only, *show_raw_keys, draft);
}

#[allow(clippy::too_many_arguments)]
fn fields_table(
    ui: &mut egui::Ui,
    pal: Palette,
    report: &BankReport,
    filter: &str,
    group: Option<FieldKind>,
    changed_only: bool,
    show_raw_keys: bool,
    mut draft: Option<&mut EditDraft>,
) {
    let query = filter.trim().to_lowercase();
    let visible: Vec<_> = FIELDS
        .iter()
        .filter_map(|field| {
            let orig = *report.fields.get(field.key)?;
            if group.is_some_and(|g| g != field.kind) {
                return None;
            }
            if !query.is_empty()
                && !field.label.to_lowercase().contains(&query)
                && !field.key.to_lowercase().contains(&query)
            {
                return None;
            }
            if changed_only {
                let is_dirty = draft.as_deref().is_some_and(|d| {
                    d.values
                        .get(field.key)
                        .is_some_and(|v| parse_input(v, u64::MAX).ok() != Some(orig))
                });
                if !is_dirty {
                    return None;
                }
            }
            Some((field, orig))
        })
        .collect();

    theme::surface_frame(pal).inner_margin(12).show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        egui::Grid::new("fields_grid_v2")
            .num_columns(if show_raw_keys { 3 } else { 2 })
            .striped(true)
            .min_row_height(34.0)
            .spacing([14.0, 6.0])
            .show(ui, |ui| {
                ui.label(theme::muted(pal, "字段名称").strong());
                if show_raw_keys {
                    ui.label(theme::muted(pal, "原始字段键").strong());
                }
                ui.label(theme::muted(pal, "数值 / 直接编辑").strong());
                ui.end_row();
                for (field, orig) in &visible {
                    ui.label(RichText::new(field.label).size(13.5)).on_hover_text(field.key);
                    if show_raw_keys {
                        ui.label(theme::muted(pal, field.key).monospace().size(12.0));
                    }
                    if let Some(d) = draft.as_deref_mut().filter(|_| edit_policy::can_edit(field.key)) {
                        inline_field_control(ui, pal, field, report.bank_version, *orig, d);
                    } else {
                        let txt = if field.kind == FieldKind::Flag {
                            if *orig == 0 { "否 · 0".into() } else { "是 · 1".into() }
                        } else {
                            orig.to_string()
                        };
                        ui.label(theme::muted(pal, txt).monospace().size(13.0));
                    }
                    ui.end_row();
                }
            });
        ui.add_space(6.0);
        ui.label(theme::muted(pal, format!("显示 {} / {} 项字段", visible.len(), report.fields.len())).size(11.5));
    });
}

fn inline_field_control(
    ui: &mut egui::Ui,
    pal: Palette,
    field: &Field,
    version: u32,
    original: u64,
    draft: &mut EditDraft,
) {
    let Some(input) = draft.values.get_mut(field.key) else {
        return;
    };
    ui.horizontal(|ui| {
        if field.kind == FieldKind::Flag {
            let enabled = input == "1";
            let label = if enabled { "是 · 1" } else { "否 · 0" };
            if theme::segmented_button(ui, pal, enabled, label).clicked() {
                *input = if enabled { "0".into() } else { "1".into() };
            }
        } else {
            ui.add(egui::TextEdit::singleline(input).desired_width(110.0).char_limit(16));
        }
        match parse_input(input, field.maximum(version)) {
            Ok(val) if val != original => {
                ui.label(RichText::new(format!("原 {original}")).color(pal.amber).size(11.5));
                if ui.small_button("还原").clicked() {
                    *input = original.to_string();
                }
            }
            Err(err) => {
                ui.colored_label(pal.danger, RichText::new(err).size(11.5));
            }
            _ => {}
        }
    });
}

pub(super) fn fields_view(
    ui: &mut egui::Ui,
    pal: Palette,
    report: &BankReport,
    filter: &mut String,
    group: &mut Option<FieldKind>,
    draft: Option<&mut EditDraft>,
    role_bans_only: bool,
) {
    if role_bans_only {
        role_bans_tab(ui, pal, report, draft);
    } else {
        let mut dummy_changed = false;
        let mut show_keys = true;
        fields_tab(ui, pal, report, filter, group, &mut dummy_changed, &mut show_keys, draft);
    }
}

// =========================================================================
// EDIT DRAFT, ACTIONS & MODALS
// =========================================================================
#[derive(Default, Clone)]
pub(super) struct EditDraft {
    values: BTreeMap<String, String>,
    player_name: String,
}

impl EditDraft {
    fn from_report(report: &BankReport) -> Self {
        Self {
            player_name: report.player_name.clone().unwrap_or_default(),
            values: report
                .fields
                .iter()
                .filter(|(key, _)| edit_policy::can_edit(key))
                .map(|(key, val)| (key.clone(), val.to_string()))
                .collect(),
        }
    }

    fn desired_name(&self, report: &BankReport) -> Option<&str> {
        let orig = report.player_name.as_deref().unwrap_or("");
        (self.player_name != orig && self.name_error(report).is_none())
            .then_some(self.player_name.as_str())
    }

    fn name_error(&self, report: &BankReport) -> Option<String> {
        let orig = report.player_name.as_deref().unwrap_or("");
        if self.player_name == orig {
            return None;
        }
        if let Err(err) = bank::validate_player_name(&self.player_name) {
            return Some(err);
        }
        let bytes = self.player_name.len();
        if !(3..=17).contains(&bytes) {
            return Some(format!("当前 {bytes} 字节，需为 3–17 UTF-8 字节（保存时将跳过改名）。"));
        }
        None
    }

    fn changed_count(&self, report: &BankReport) -> usize {
        let name_changed = usize::from(self.desired_name(report).is_some());
        name_changed
            + self
                .values
                .iter()
                .filter(|(k, v)| parse_input(v, u64::MAX).ok() != report.fields.get(*k).copied())
                .count()
    }

    fn parsed(&self, report: &BankReport) -> Result<BTreeMap<String, u64>, String> {
        let mut fields = report.fields.clone();
        for field in FIELDS
            .iter()
            .filter(|f| f.since <= report.bank_version && edit_policy::can_edit(f.key))
        {
            if let Some(raw) = self.values.get(field.key) {
                let val = parse_input(raw, field.maximum(report.bank_version))
                    .map_err(|e| format!("{}：{e}", field.label))?;
                fields.insert(field.key.to_owned(), val);
            }
        }
        Ok(fields)
    }
}

#[derive(Clone, Copy)]
enum EditAction {
    Save,
    SaveAs,
    Discard,
    #[cfg(not(feature = "role-ban-only"))]
    PreviewPreset,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Confirmation {
    Discard,
    Close,
}

impl Viewer {
    fn handle_action(&mut self, action: EditAction) {
        match action {
            EditAction::Save => self.save_edit(false),
            EditAction::SaveAs => self.save_edit(true),
            EditAction::Discard => {
                if self.has_unsaved_changes() {
                    self.confirmation = Some(Confirmation::Discard);
                } else {
                    self.edit = None;
                    self.sync_live_draft();
                }
            }
            #[cfg(not(feature = "role-ban-only"))]
            EditAction::PreviewPreset => self.prepare_preset_preview(),
        }
    }

    #[cfg(not(feature = "role-ban-only"))]
    fn prepare_preset_preview(&mut self) {
        let Some(report) = self.current_report().cloned() else {
            return;
        };
        let Some(draft) = self.edit.as_ref() else {
            return;
        };
        match draft
            .parsed(&report)
            .and_then(|fields| crate::alien_preset::apply(&report, &fields))
        {
            Ok(preset) => {
                if preset.changes.is_empty() {
                    self.status = "当前存档已完全符合异形选人预设条件。".into();
                } else {
                    self.preset_preview = Some(preset);
                }
                self.error = None;
            }
            Err(err) => self.error = Some(format!("无法预览预设：{err}")),
        }
    }

    fn save_edit(&mut self, save_as: bool) {
        let Some(report) = self.current_report().cloned() else {
            return;
        };
        let Some(draft) = self.edit.as_ref() else {
            return;
        };
        let fields = match draft.parsed(&report) {
            Ok(f) => f,
            Err(err) => {
                self.error = Some(err);
                return;
            }
        };
        let destination = if save_as {
            let name = report
                .path
                .file_name()
                .and_then(|v| v.to_str())
                .unwrap_or("RR.SC2Bank");
            let mut dialog = rfd::FileDialog::new()
                .add_filter("SC2Bank", &["SC2Bank"])
                .set_file_name(name);
            if let Some(parent) = report.path.parent() {
                dialog = dialog.set_directory(parent);
            }
            let Some(path) = dialog.save_file() else {
                return;
            };
            path
        } else {
            report.path.clone()
        };
        match bank::save_modified(&report, &fields, draft.desired_name(&report), &destination) {
            Ok(outcome) => {
                let backup = outcome.backup_path.as_ref().map_or_else(String::new, |p| format!("（备份：{}）", p.display()));
                self.status = format!("已保存：{}{backup}", outcome.report.path.display());
                self.error = None;
                self.edit = None;
                self.confirmation = None;
                if let Some((idx, rep)) = self
                    .data
                    .reports
                    .iter_mut()
                    .enumerate()
                    .find(|(_, r)| same_path(&r.path, &outcome.report.path))
                {
                    *rep = outcome.report;
                    self.report = Some(idx);
                } else {
                    self.report = Some(self.data.reports.len());
                    self.data.reports.push(outcome.report);
                }
                self.sync_live_draft();
            }
            Err(err) => self.error = Some(format!("保存失败：{err}")),
        }
    }

    fn render_modals(&mut self, context: &egui::Context, pal: Palette) {
        self.render_issues_modal(context, pal);
        self.render_scan_modal(context, pal);
        self.render_diff_modal(context, pal);
        self.render_confirm_modal(context);
        #[cfg(not(feature = "role-ban-only"))]
        self.render_preset_modal(context, pal);
    }

    fn render_issues_modal(&mut self, context: &egui::Context, pal: Palette) {
        if self.active_modal != Some(ActiveModal::Issues) {
            return;
        }
        let mut open = true;
        egui::Window::new("扫描与解析提示")
            .open(&mut open)
            .default_width(580.0)
            .show(context, |ui| {
                egui::ScrollArea::vertical().max_height(380.0).show(ui, |ui| {
                    for issue in &self.data.issues {
                        theme::card_frame(pal).inner_margin(10).show(ui, |ui| {
                            ui.colored_label(pal.amber, issue);
                        });
                        ui.add_space(4.0);
                    }
                });
            });
        if !open {
            self.active_modal = None;
        }
    }

    fn render_scan_modal(&mut self, context: &egui::Context, pal: Palette) {
        if self.active_modal != Some(ActiveModal::Scan) {
            return;
        }
        let mut open = true;
        let mut trigger_scan = false;
        let mut trigger_default = false;
        egui::Window::new("手动路径与扫描设置")
            .open(&mut open)
            .collapsible(false)
            .default_width(520.0)
            .show(context, |ui| {
                ui.label(theme::muted(pal, "输入 SC2 Accounts 目录、单个存档或录像路径").size(12.0));
                ui.add(egui::TextEdit::singleline(&mut self.root).desired_width(480.0));
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.label("目标存档名");
                    ui.add(egui::TextEdit::singleline(&mut self.target).desired_width(160.0));
                });
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    if ui.add(theme::primary_button(pal, "读取路径")).clicked() {
                        trigger_scan = true;
                    }
                    if ui.button("扫描默认位置").clicked() {
                        trigger_default = true;
                    }
                });
            });
        if !open {
            self.active_modal = None;
        }
        if trigger_scan {
            self.scan_input(context);
        } else if trigger_default {
            if let Some(path) = paths::default_root() {
                self.root = path.display().to_string();
                self.active_modal = None;
                self.start(path, context);
            } else {
                self.error = Some("未找到默认存档位置，请手动指定 Accounts 目录。".into());
            }
        }
    }

    fn render_diff_modal(&mut self, context: &egui::Context, pal: Palette) {
        if self.active_modal != Some(ActiveModal::Diff) {
            return;
        }
        let Some((report, draft)) = self.current_report().cloned().zip(self.edit.clone()) else {
            self.active_modal = None;
            return;
        };
        let mut open = true;
        egui::Window::new("待保存改动明细")
            .open(&mut open)
            .collapsible(false)
            .default_width(480.0)
            .show(context, |ui| {
                egui::ScrollArea::vertical().max_height(360.0).show(ui, |ui| {
                    if let Some(name) = draft.desired_name(&report) {
                        ui.label(format!(
                            "局内名字：{} → {name}",
                            report.player_name.as_deref().unwrap_or("（空）")
                        ));
                    }
                    for field in FIELDS {
                        let Some(orig) = report.fields.get(field.key).copied() else {
                            continue;
                        };
                        let Some(raw) = draft.values.get(field.key) else {
                            continue;
                        };
                        if let Ok(next) = parse_input(raw, u64::MAX) {
                            if next != orig {
                                ui.horizontal(|ui| {
                                    ui.label(field.label);
                                    ui.label(RichText::new(format!("{orig} → {next}")).monospace().color(pal.amber));
                                });
                            }
                        }
                    }
                });
            });
        if !open {
            self.active_modal = None;
        }
    }

    #[cfg(not(feature = "role-ban-only"))]
    fn render_preset_modal(&mut self, context: &egui::Context, pal: Palette) {
        let Some(preset) = self.preset_preview.clone() else {
            return;
        };
        let mut apply_now = false;
        let mut cancel = false;
        let mut open = true;
        egui::Window::new(format!("预览异形选人预设 · 共修正 {} 项", preset.changes.len()))
            .open(&mut open)
            .collapsible(false)
            .default_width(540.0)
            .show(context, |ui| {
                ui.label(theme::muted(pal, crate::alien_preset::LIMITS).size(12.0));
                ui.add_space(8.0);
                egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
                    for c in &preset.changes {
                        theme::card_frame(pal).inner_margin(8).show(ui, |ui| {
                            ui.set_min_width(ui.available_width());
                            ui.horizontal(|ui| {
                                ui.strong(c.label).on_hover_text(&c.key);
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    ui.label(
                                        RichText::new(format!("{} → {}", c.before, c.after))
                                            .monospace()
                                            .color(pal.accent)
                                            .strong(),
                                    );
                                });
                            });
                            ui.label(theme::muted(pal, c.reason).size(11.5));
                        });
                        ui.add_space(4.0);
                    }
                });
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    if ui.add(theme::primary_button(pal, "应用到草稿")).clicked() {
                        apply_now = true;
                    }
                    if ui.button("取消").clicked() {
                        cancel = true;
                    }
                });
            });
        if apply_now {
            if let Some(draft) = self.edit.as_mut() {
                for (k, v) in &preset.fields {
                    draft.values.insert(k.clone(), v.to_string());
                }
                self.status = format!("已应用 {} 项预设改动到草稿，点击底部「保存原存档」写入。", preset.changes.len());
            }
            self.preset_preview = None;
        } else if !open || cancel {
            self.preset_preview = None;
        }
    }

    fn render_confirm_modal(&mut self, context: &egui::Context) {
        let Some(kind) = self.confirmation else {
            return;
        };
        let title = match kind {
            Confirmation::Discard => "确认放弃修改",
            Confirmation::Close => "存档修改尚未保存",
        };
        egui::Window::new(title)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .show(context, |ui| {
                ui.label("未保存的修改将被丢弃，源文件不会改变。");
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui.button("继续编辑").clicked() {
                        self.confirmation = None;
                    }
                    if ui.button("确认放弃").clicked() {
                        self.confirmation = None;
                        self.edit = None;
                        if kind == Confirmation::Close {
                            self.allow_close = true;
                            context.send_viewport_cmd(egui::ViewportCommand::Close);
                        } else {
                            self.sync_live_draft();
                            self.status = "已放弃未保存的修改。".into();
                        }
                    }
                });
            });
    }
}

fn count_effective_bans(draft: &EditDraft) -> usize {
    (1..=10)
        .filter(|id| draft.values.get(&format!("lv_modRoleBan[{id}]")).is_some_and(|v| v == "1"))
        .count()
}

fn metric(report: &BankReport, key: &str) -> String {
    report
        .metric(key)
        .map_or_else(|| "—".into(), |number| number.to_string())
}

fn win_rate(report: &BankReport) -> String {
    let values = report
        .metric("lv_statsGamesPlayed")
        .zip(report.metric("lv_statsGamesWon"));
    if let Some((played, won)) = values {
        if let (Ok(played), Ok(won)) = (u32::try_from(played), u32::try_from(won)) {
            if played > 0 {
                return format!("{:.1}%", f64::from(won) / f64::from(played) * 100.0);
            }
        }
    }
    "—".into()
}

fn ratio_f32(num: u64, den: u64) -> f32 {
    if den == 0 {
        return 0.0;
    }
    let permille = num.saturating_mul(1000).checked_div(den).unwrap_or(0).min(1000);
    f32::from(u16::try_from(permille).unwrap_or(0)) / 1000.0
}

fn parse_input(input: &str, maximum: u64) -> Result<u64, String> {
    let text = input.trim();
    if text.is_empty() || !text.bytes().all(|b| b.is_ascii_digit()) {
        return Err("必须为非负整数".into());
    }
    let number = text.parse::<u64>().map_err(|_| "整数过大".to_owned())?;
    if number > maximum {
        return Err(format!("不能超过 {maximum}"));
    }
    Ok(number)
}

fn same_path(left: &Path, right: &Path) -> bool {
    left == right
        || left
            .canonicalize()
            .ok()
            .zip(right.canonicalize().ok())
            .is_some_and(|(l, r)| l == r)
}
