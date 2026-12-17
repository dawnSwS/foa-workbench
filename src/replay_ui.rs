use eframe::egui::{self, RichText};

use crate::model::{BankReport, FieldKind};
use crate::replay::{ReplayBank, ReplayPlayer, ReplayReport};
use crate::theme::{self, Palette};

use super::Tab;

#[path = "alien_selection_ui.rs"]
mod alien_selection_ui;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum Page {
    #[default]
    AlienSelection,
    Players,
    Source,
}

#[derive(Clone, Default)]
struct PlayerFilter {
    query: String,
    missing_only: bool,
}

pub(super) fn view(
    ui: &mut egui::Ui,
    replay: &mut ReplayReport,
    page: &mut Page,
    selected: &mut Option<usize>,
    tab: &mut Tab,
    filter: &mut String,
    group: &mut Option<FieldKind>,
) {
    let pal = theme::palette(ui.ctx());
    if selected.is_some_and(|index| index >= replay.players.len()) {
        *selected = None;
    }

    replay_header_bar(ui, pal, replay, page, selected);
    ui.add_space(10.0);

    let scroll_id = match page {
        Page::Players => "replay_players_v2",
        Page::AlienSelection => "alien_selection_v2",
        Page::Source => "replay_source_v2",
    };
    let detail_id = (*page == Page::Players).then_some(*selected).flatten();
    ui.push_id(replay.path.clone(), |ui| {
        egui::ScrollArea::vertical()
            .id_salt((scroll_id, detail_id))
            .auto_shrink([false, false])
            .show(ui, |ui| match page {
                Page::AlienSelection => alien_selection_ui::view(ui, &replay.alien_selection),
                Page::Source => replay_details(ui, pal, replay),
                Page::Players => players_page(ui, pal, replay, selected, tab, filter, group),
            });
    });
}

fn replay_header_bar(
    ui: &mut egui::Ui,
    pal: Palette,
    replay: &ReplayReport,
    page: &mut Page,
    selected: &mut Option<usize>,
) {
    theme::surface_frame(pal)
        .inner_margin(egui::vec2(14.0, 10.0))
        .show(ui, |ui| {
            theme::compact_controls(ui);
            ui.horizontal_wrapped(|ui| {
                theme::pill(ui, "只读复盘", pal.violet);
                ui.add(egui::Label::new(RichText::new(&replay.title).strong().size(15.0)).truncate());
                ui.label(
                    theme::muted(
                        pal,
                        format!(
                            "Build {} · {} 人 · {} 次同步",
                            replay.base_build,
                            replay.players.len(),
                            replay.bank_event_count
                        ),
                    )
                    .size(12.0),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    for (dest, label) in [
                        (Page::Source, "录像资料"),
                        (Page::Players, "全房玩家快照"),
                        (Page::AlienSelection, "异形选人复盘"),
                    ] {
                        if theme::segmented_button(ui, pal, *page == dest, label).clicked() {
                            *page = dest;
                            if dest == Page::Players {
                                *selected = None;
                            }
                        }
                    }
                });
            });
        });
}

fn players_page(
    ui: &mut egui::Ui,
    pal: Palette,
    replay: &mut ReplayReport,
    selected: &mut Option<usize>,
    tab: &mut Tab,
    filter: &mut String,
    group: &mut Option<FieldKind>,
) {
    if selected.is_some() {
        player_navigation(ui, pal, &replay.players, selected);
    }
    if let Some(index) = *selected {
        if let Some(player) = replay.players.get_mut(index) {
            ui.push_id(index, |ui| player_view(ui, pal, player, tab, filter, group));
        }
    } else {
        player_table(ui, pal, &replay.players, selected);
    }
}

fn bank_name(bank: Option<&ReplayBank>) -> &str {
    bank.and_then(ReplayBank::player_name)
        .filter(|name| !name.is_empty())
        .unwrap_or("未记录")
}

fn selected_bank(player: &ReplayPlayer) -> Option<&ReplayBank> {
    player
        .selected_bank
        .and_then(|index| player.banks.get(index))
}

fn selected_report(player: &ReplayPlayer) -> Option<&BankReport> {
    selected_bank(player).and_then(|bank| bank.report.as_ref())
}

fn display_value(player: &ReplayPlayer, key: &str) -> String {
    selected_report(player)
        .and_then(|report| report.metric(key))
        .map_or_else(|| "未记录".into(), |number| number.to_string())
}

fn slot(player: &ReplayPlayer) -> String {
    player.slot_id.map_or_else(
        || "—".into(),
        |id| u64::from(id).saturating_add(1).to_string(),
    )
}

fn player_matches(player: &ReplayPlayer, filter: &PlayerFilter) -> bool {
    if filter.missing_only && selected_report(player).is_some() {
        return false;
    }
    let query = filter.query.trim().to_lowercase();
    if query.is_empty() {
        return true;
    }
    [
        player.name.as_str(),
        player.toon_handle.as_str(),
        bank_name(selected_bank(player)),
    ]
    .iter()
    .any(|text| text.to_lowercase().contains(&query))
        || slot(player) == query
}

fn player_table(
    ui: &mut egui::Ui,
    pal: Palette,
    players: &[ReplayPlayer],
    selected: &mut Option<usize>,
) {
    let id = ui.make_persistent_id("player_filter_v2");
    let mut filter = ui.data_mut(|data| data.get_temp::<PlayerFilter>(id).unwrap_or_default());

    theme::surface_frame(pal).inner_margin(14).show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        ui.horizontal_wrapped(|ui| {
            theme::compact_controls(ui);
            ui.add(
                egui::TextEdit::singleline(&mut filter.query)
                    .id_salt("player_search_v2")
                    .hint_text("搜索战网名、局内名、槽位或句柄…")
                    .desired_width((ui.available_width() - 220.0).clamp(160.0, 320.0)),
            );
            ui.checkbox(&mut filter.missing_only, "仅未记录数据");
            if !filter.query.is_empty() && ui.small_button("清除").clicked() {
                filter.query.clear();
            }
        });

        let visible: Vec<_> = players
            .iter()
            .enumerate()
            .filter(|(_, p)| player_matches(p, &filter))
            .collect();
        ui.label(
            theme::muted(
                pal,
                format!("显示 {} / {} 名玩家 · 点击任意行查看快照详情", visible.len(), players.len()),
            )
            .size(11.5),
        );
        ui.data_mut(|data| data.insert_temp(id, filter));
        ui.add_space(6.0);

        player_table_header(ui, pal);
        for (pos, (index, player)) in visible.iter().enumerate() {
            player_row(ui, pal, player, *index, pos % 2 == 0, selected);
        }
        if visible.is_empty() {
            ui.add_space(14.0);
            ui.label(theme::muted(pal, "无符合当前搜索及筛选条件的玩家。"));
        }
    });
}

const TABLE_COLUMNS: [(&str, f32); 6] = [
    ("槽位 / 玩家", 0.30),
    ("游戏次数", 0.11),
    ("游戏胜利", 0.11),
    ("HMMR", 0.12),
    ("AMMR", 0.12),
    ("快照状态", 0.24),
];

fn table_cell(ui: &mut egui::Ui, width: f32, content: impl FnOnce(&mut egui::Ui)) {
    ui.allocate_ui_with_layout(
        egui::vec2(width, 0.0),
        egui::Layout::top_down(egui::Align::Min),
        |ui| {
            ui.set_width(width);
            content(ui);
        },
    );
}

fn player_table_header(ui: &mut egui::Ui, pal: Palette) {
    egui::Frame::NONE
        .inner_margin(egui::vec2(8.0, 5.0))
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            let width = (ui.available_width() - 40.0).max(0.0);
            ui.horizontal_top(|ui| {
                for (title, fraction) in TABLE_COLUMNS {
                    table_cell(ui, width * fraction, |ui| {
                        ui.label(theme::muted(pal, title).size(11.5).strong());
                    });
                }
            });
        });
}

fn player_row(
    ui: &mut egui::Ui,
    pal: Palette,
    player: &ReplayPlayer,
    index: usize,
    shaded: bool,
    selected: &mut Option<usize>,
) {
    let row = egui::Frame::NONE
        .fill(if shaded { pal.row_alt } else { pal.surface })
        .corner_radius(6)
        .inner_margin(egui::vec2(8.0, 6.0))
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing = egui::vec2(8.0, 2.0);
            let width = (ui.available_width() - 40.0).max(0.0);
            ui.horizontal_top(|ui| {
                for (column, (_, fraction)) in TABLE_COLUMNS.into_iter().enumerate() {
                    table_cell(ui, width * fraction, |ui| player_cell(ui, pal, player, column));
                }
            });
        });
    if ui
        .interact(
            row.response.rect,
            ui.scope_id().with(("player_row_v2", index)),
            egui::Sense::click(),
        )
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
    {
        *selected = Some(index);
    }
}

fn player_cell(ui: &mut egui::Ui, pal: Palette, player: &ReplayPlayer, column: usize) {
    match column {
        0 => {
            let name = format!("#{} · {}", slot(player), player.name);
            ui.add(egui::Label::new(RichText::new(&name).strong().color(pal.accent).size(13.5)).truncate());
            let sub = format!("局内名：{}", bank_name(selected_bank(player)));
            ui.add(egui::Label::new(theme::muted(pal, sub).size(11.5)).truncate());
        }
        1..=4 => {
            let key = match column {
                1 => "lv_statsGamesPlayed",
                2 => "lv_statsGamesWon",
                3 => "lv_alienSelectionHMMR",
                _ => "lv_alienSelectionAMMR",
            };
            let val = display_value(player, key);
            ui.label(RichText::new(val).monospace().size(13.0));
        }
        _ => {
            let snapshot = selected_bank(player).map_or_else(
                || format!("{} 份 · 未选", player.banks.len()),
                |bank| format!("{} · {} 份", bank.name, player.banks.len()),
            );
            ui.add(egui::Label::new(theme::muted(pal, snapshot).size(11.5)).truncate());
            let (status, color) = selected_report(player).map_or_else(
                || ("无统计载荷".into(), pal.amber),
                |report| (format!("{} 字段 · v{}", report.fields.len(), report.bank_version), pal.emerald),
            );
            ui.label(RichText::new(status).color(color).size(11.5));
        }
    }
}

fn player_navigation(
    ui: &mut egui::Ui,
    pal: Palette,
    players: &[ReplayPlayer],
    selected: &mut Option<usize>,
) {
    let current = selected.unwrap_or_default();
    theme::surface_frame(pal)
        .inner_margin(egui::vec2(12.0, 8.0))
        .show(ui, |ui| {
            theme::compact_controls(ui);
            ui.horizontal_wrapped(|ui| {
                if ui.button("← 返回玩家列表").clicked() {
                    *selected = None;
                }
                let label = players.get(current).map_or_else(String::new, |p| {
                    format!("#{} · {}", slot(p), p.name)
                });
                egui::ComboBox::from_id_salt("quick_player_v2")
                    .selected_text(label)
                    .width(220.0)
                    .truncate()
                    .show_ui(ui, |ui| {
                        for (index, player) in players.iter().enumerate() {
                            ui.selectable_value(
                                selected,
                                Some(index),
                                format!("#{} · {}", slot(player), player.name),
                            );
                        }
                    });
                if ui.add_enabled(current > 0, egui::Button::new("上一位")).clicked() {
                    *selected = current.checked_sub(1);
                }
                if ui
                    .add_enabled(current + 1 < players.len(), egui::Button::new("下一位"))
                    .clicked()
                {
                    *selected = Some(current + 1);
                }
            });
        });
    ui.add_space(8.0);
}

fn player_view(
    ui: &mut egui::Ui,
    pal: Palette,
    player: &mut ReplayPlayer,
    tab: &mut Tab,
    filter: &mut String,
    group: &mut Option<FieldKind>,
) {
    theme::surface_frame(pal).inner_margin(14).show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(format!("#{} · {}", slot(player), player.name)).size(18.0).strong());
            ui.label(theme::muted(pal, &player.toon_handle).monospace().size(12.0));
        });
        ui.add_space(6.0);
        snapshot_picker(ui, player);
        if let Some(bank) = selected_bank(player) {
            ui.horizontal_wrapped(|ui| {
                ui.label(theme::muted(pal, format!("快照局内名：{}", bank_name(Some(bank)))).size(12.5));
                if let Some(report) = bank.report.as_ref() {
                    theme::pill(
                        ui,
                        &format!("{} 字段 · Bank v{}", report.fields.len(), report.bank_version),
                        pal.emerald,
                    );
                } else {
                    theme::pill(ui, "无可解码统计载荷", pal.amber);
                }
            });
        }
    });

    warning_group(ui, pal, "player_warnings_v2", "玩家审查提示", &player.warnings);
    let Some(bank) = selected_bank(player) else {
        ui.colored_label(pal.amber, "录像没有记录此玩家的存档快照。");
        return;
    };
    warning_group(ui, pal, "bank_warnings_v2", "快照审查提示", &bank.warnings);

    if let Some(report) = bank.report.as_ref() {
        ui.add_space(10.0);
        ui.horizontal_wrapped(|ui| {
            theme::compact_controls(ui);
            for (dest, label) in [
                (Tab::Overview, "存档概览"),
                (Tab::RoleBans, "角色限制"),
                (Tab::Fields, "全部字段"),
            ] {
                if theme::segmented_button(ui, pal, *tab == dest, label).clicked() {
                    *tab = dest;
                }
            }
        });
        ui.add_space(8.0);
        match tab {
            Tab::Overview => super::readonly_overview(ui, pal, report),
            Tab::Fields => super::fields_view(ui, pal, report, filter, group, None, false),
            Tab::RoleBans => super::fields_view(ui, pal, report, filter, group, None, true),
        }
    } else {
        ui.label(theme::muted(pal, "快照中无可解码的统计载荷，原始记录列于下方。"));
    }
    raw_bank(ui, bank);
}

fn snapshot_picker(ui: &mut egui::Ui, player: &mut ReplayPlayer) {
    ui.horizontal_wrapped(|ui| {
        theme::compact_controls(ui);
        ui.label("同步快照");
        let label = selected_bank(player).map_or_else(|| "无快照".into(), snapshot_label);
        egui::ComboBox::from_id_salt("replay_snapshot_v2")
            .selected_text(label)
            .width(ui.available_width().min(340.0))
            .truncate()
            .show_ui(ui, |ui| {
                for (index, bank) in player.banks.iter().enumerate() {
                    let status = if bank.report.is_some() { "可解码" } else { "未记录" };
                    ui.selectable_value(
                        &mut player.selected_bank,
                        Some(index),
                        format!("#{} · {} · {status}", index + 1, snapshot_label(bank)),
                    );
                }
            });
    });
}

fn snapshot_label(bank: &ReplayBank) -> String {
    format!("{} · 循环 {}", bank.name, bank.gameloop)
}

pub(super) fn warnings(ui: &mut egui::Ui, messages: &[String]) {
    let pal = theme::palette(ui.ctx());
    for message in messages {
        ui.add(egui::Label::new(RichText::new(message).color(pal.amber).size(12.5)).wrap());
    }
}

fn warning_group(ui: &mut egui::Ui, pal: Palette, id: &str, title: &str, messages: &[String]) {
    if !messages.is_empty() {
        ui.add_space(6.0);
        egui::CollapsingHeader::new(
            RichText::new(format!("{title} · {}", messages.len())).color(pal.amber),
        )
        .id_salt(id)
        .show(ui, |ui| warnings(ui, messages));
    }
}

fn raw_bank(ui: &mut egui::Ui, bank: &ReplayBank) {
    ui.add_space(8.0);
    ui.collapsing("原始存档键与同步信息", |ui| {
        ui.label(format!(
            "Bank {} · 起始循环 {} · 结束循环 {} · 签名字节数 {}",
            bank.name,
            bank.gameloop,
            bank.end_gameloop
                .map_or_else(|| "未结束".into(), |v| v.to_string()),
            bank.signature.len()
        ));
        for (section, keys) in &bank.sections {
            ui.collapsing(section, |ui| {
                for (name, key) in keys {
                    ui.label(RichText::new(format!("{name} ({}): {}", key.value_type, key.data)).monospace().size(12.0));
                }
            });
        }
    });
}

fn replay_details(ui: &mut egui::Ui, pal: Palette, replay: &ReplayReport) {
    theme::surface_frame(pal).inner_margin(16).show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        ui.strong(&replay.title);
        ui.add(egui::Label::new(theme::muted(pal, replay.path.display().to_string()).monospace().size(12.0)).wrap());
        ui.add_space(10.0);
        let metrics = [
            ("录像 Build", replay.base_build.to_string()),
            ("解析协议", replay.protocol_build.to_string()),
            ("游戏循环", replay.elapsed_game_loops.to_string()),
            ("Bank 事件", replay.bank_event_count.to_string()),
            ("玩家人数", replay.players.len().to_string()),
            ("未匹配快照", replay.unmapped_banks.len().to_string()),
        ];
        ui.columns(3, |cols| {
            for (idx, (label, value)) in metrics.into_iter().enumerate() {
                if let Some(col) = cols.get_mut(idx % 3) {
                    theme::card_frame(pal).inner_margin(10).show(col, |ui| {
                        ui.set_min_width(ui.available_width());
                        ui.label(theme::muted(pal, label).size(11.5));
                        ui.label(RichText::new(value).monospace().strong().size(16.0));
                    });
                    col.add_space(6.0);
                }
            }
        });
    });

    warning_group(ui, pal, "replay_warnings_v2", "录像审查提示", &replay.warnings);
    if !replay.unmapped_banks.is_empty() {
        ui.add_space(8.0);
        ui.collapsing(
            format!("未匹配玩家的快照 · {}", replay.unmapped_banks.len()),
            |ui| {
                for (index, bank) in replay.unmapped_banks.iter().enumerate() {
                    ui.push_id(index, |ui| {
                        ui.strong(format!("#{} · {}", index + 1, snapshot_label(bank)));
                        raw_bank(ui, bank);
                    });
                }
            },
        );
    }
}
