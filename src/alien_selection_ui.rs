//! Visual native-egui forensics view for alien selection facts and bounded score intervals.
use std::collections::BTreeMap;

use eframe::egui::{self, Color32, FontId, RichText, Stroke};

use crate::alien_selection::ranges::{self, ComparisonAnalysis, PairwiseRelation, Verdict};
use crate::alien_selection::{
    mmr_choice_explanation, Availability, MmrModifier, MmrSource, PlayerScore, RoundAnalysis,
    ScoreRange, SelectionAnalysis,
};
use crate::replay::AlienSelectionReview;
use crate::theme::{self, Palette};

use super::warnings;

#[derive(Clone, Copy, Default)]
struct ReviewState {
    round: u8,
    player: Option<u32>,
}

pub(super) fn view(ui: &mut egui::Ui, review: &AlienSelectionReview) {
    let pal = theme::palette(ui.ctx());
    let state_id = ui.make_persistent_id((
        "selection_navigation_v2",
        &review.player_names,
        observed_id(review, 1),
        observed_id(review, 2),
    ));
    let mut state = ui
        .ctx()
        .data_mut(|data| data.get_temp::<ReviewState>(state_id))
        .unwrap_or_default();

    observed_results(ui, pal, review, &mut state);
    ui.add_space(10.0);

    let Some(analysis) = review.analysis.as_ref() else {
        theme::surface_frame(pal).show(ui, |ui| {
            ui.colored_label(pal.amber, "当前录像无法计算选人评分。");
            warnings(ui, &review.notes);
        });
        return;
    };

    ensure_round(analysis, &mut state);
    round_telemetry_bar(ui, pal, analysis, &mut state);
    ui.add_space(10.0);

    if let Some(round) = analysis.rounds.iter().find(|r| r.round == state.round) {
        resolve_player(&mut state, round, observed_id(review, round.round));
        ui.push_id(round.round, |ui| {
            forensics_split(ui, pal, round, review, &mut state.player);
            round_notes(ui, pal, round);
        });
    }
    ui.ctx().data_mut(|data| data.insert_temp(state_id, state));
    review_notes(ui, pal, review, analysis);
}

fn ensure_round(analysis: &SelectionAnalysis, state: &mut ReviewState) {
    if !analysis.rounds.iter().any(|r| r.round == state.round) {
        state.round = analysis.rounds.first().map_or(1, |r| r.round);
        state.player = None;
    }
}

fn observed_results(
    ui: &mut egui::Ui,
    pal: Palette,
    review: &AlienSelectionReview,
    state: &mut ReviewState,
) {
    if ui.available_width() >= 520.0 {
        ui.columns(2, |columns| {
            for (column, round) in columns.iter_mut().zip([1, 2]) {
                observed_card(column, pal, review, round, state);
            }
        });
    } else {
        for round in [1, 2] {
            observed_card(ui, pal, review, round, state);
            ui.add_space(6.0);
        }
    }
}

fn observed_card(
    ui: &mut egui::Ui,
    pal: Palette,
    review: &AlienSelectionReview,
    round: u8,
    state: &mut ReviewState,
) {
    let selected = state.round == round;
    let has_round = review
        .analysis
        .as_ref()
        .is_some_and(|a| a.rounds.iter().any(|r| r.round == round));
    let frame = if selected {
        theme::accent_frame(pal).inner_margin(12)
    } else {
        theme::surface_frame(pal).inner_margin(12)
    };
    let response = frame
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            observed_card_body(ui, pal, review, round);
        })
        .response
        .interact(egui::Sense::click());
    if has_round && response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() && !selected {
        state.round = round;
        state.player = None;
    }
}

fn observed_card_body(
    ui: &mut egui::Ui,
    pal: Palette,
    review: &AlienSelectionReview,
    round: u8,
) {
    let observations: Vec<_> = review
        .observed
        .iter()
        .filter(|obs| obs.role == round_role(round))
        .collect();
    ui.horizontal(|ui| {
        ui.label(theme::muted(pal, format!("第 {round} 轮 · {}", round_role(round))).size(12.0));
        if !observations.is_empty() {
            theme::pill(ui, "录像已证实", pal.emerald);
        }
    });
    ui.add_space(4.0);
    if observations.is_empty() {
        let single_round = review
            .analysis
            .as_ref()
            .is_some_and(|a| a.rounds.len() == 1 && !a.rounds.iter().any(|r| r.round == 2));
        if round == 2 && single_round {
            ui.label(theme::muted(pal, "本局仅执行首轮 · 无第二轮").size(15.0));
        } else {
            ui.colored_label(pal.amber, "未确认 · 缺少当选证据");
        }
        return;
    }
    for obs in observations {
        let name = player_label(obs.player_id, &review.player_names);
        ui.add(egui::Label::new(RichText::new(&name).size(17.0).strong()).truncate())
            .on_hover_text(format!("{name}\n证据时点：游戏循环 {}", obs.gameloop));
        ui.label(theme::muted(pal, format!("证据循环 {}", obs.gameloop)).size(11.5));
    }
}

fn round_telemetry_bar(
    ui: &mut egui::Ui,
    pal: Palette,
    analysis: &SelectionAnalysis,
    state: &mut ReviewState,
) {
    theme::surface_frame(pal)
        .inner_margin(egui::vec2(14.0, 10.0))
        .show(ui, |ui| {
            theme::compact_controls(ui);
            ui.horizontal_wrapped(|ui| {
                for round in &analysis.rounds {
                    let selected = state.round == round.round;
                    let label = format!("第 {} 轮 · {}", round.round, round_role(round.round));
                    if theme::segmented_button(ui, pal, selected, &label).clicked() && !selected {
                        state.round = round.round;
                        state.player = None;
                    }
                }
                ui.add_space(8.0);
                theme::pill(
                    ui,
                    &format!("全房 HMMR 均值 {}", number(analysis.average_hmmr)),
                    pal.cyan,
                );
                if let Some(round) = analysis.rounds.iter().find(|r| r.round == state.round) {
                    round_pills(ui, pal, round);
                }
            });
            if analysis.average_hmmr.is_none() {
                ui.add_space(4.0);
                ui.colored_label(
                    pal.amber,
                    "全房均值未确定，无法计算完整总分；已知评分分项单独显示。",
                );
            }
        });
}

fn round_pills(ui: &mut egui::Ui, pal: Palette, round: &RoundAnalysis) {
    let mod_text = match round.modifier {
        Some(MmrModifier::Full) => "× 1",
        Some(MmrModifier::Half) => "× 0.5",
        Some(MmrModifier::FullOrHalf) => "× 0.5 或 × 1",
        None => "倍率未定",
    };
    theme::pill(
        ui,
        &format!("目标 MMR {} ({mod_text})", number(round.target_mmr)),
        pal.accent,
    );
    let fb_text = match round.fallback {
        Some(true) => "回退: 已恢复全员",
        Some(false) => "回退: 未触发",
        None => "回退: 未确定",
    };
    theme::pill(ui, fb_text, pal.muted);
    let avail_color = if round.availability == Availability::CompleteRanges {
        pal.emerald
    } else {
        pal.amber
    };
    theme::pill(ui, availability(round.availability), avail_color);
}

fn forensics_split(
    ui: &mut egui::Ui,
    pal: Palette,
    round: &RoundAnalysis,
    review: &AlienSelectionReview,
    selected: &mut Option<u32>,
) {
    let width = ui.available_width();
    if width >= 920.0 {
        let chart_width = (width * 0.56).clamp(440.0, 720.0);
        let detail_width = (width - chart_width - ui.spacing().item_spacing.x).max(320.0);
        ui.horizontal_top(|ui| {
            ui.allocate_ui_with_layout(
                egui::vec2(chart_width, 0.0),
                egui::Layout::top_down(egui::Align::Min),
                |ui| score_axis_panel(ui, pal, round, review, selected),
            );
            ui.allocate_ui_with_layout(
                egui::vec2(detail_width, 0.0),
                egui::Layout::top_down(egui::Align::Min),
                |ui| inspector_panel(ui, pal, round, review, *selected),
            );
        });
    } else {
        score_axis_panel(ui, pal, round, review, selected);
        ui.add_space(10.0);
        inspector_panel(ui, pal, round, review, *selected);
    }
}

fn axis_bounds(round: &RoundAnalysis) -> (i32, i32) {
    let mut min_v = i32::MAX;
    let mut max_v = i32::MIN;
    for player in &round.players {
        if let Some(fixed) = player.breakdown.fixed_range {
            min_v = min_v.min(fixed.min);
            max_v = max_v.max(fixed.max);
        }
        if let Some(total) = player.breakdown.total_range {
            min_v = min_v.min(total.min);
            max_v = max_v.max(total.max);
        }
    }
    if min_v >= max_v {
        (-100, 150)
    } else {
        (min_v.saturating_sub(15), max_v.saturating_add(15))
    }
}

fn score_axis_panel(
    ui: &mut egui::Ui,
    pal: Palette,
    round: &RoundAnalysis,
    review: &AlienSelectionReview,
    selected: &mut Option<u32>,
) {
    let (axis_min, axis_max) = axis_bounds(round);
    let winner = observed_id(review, round.round);
    let mut ordered: Vec<&PlayerScore> = round.players.iter().collect();
    ordered.sort_by(|a, b| {
        let a_elig = a.eligible != Some(false);
        let b_elig = b.eligible != Some(false);
        b_elig.cmp(&a_elig).then_with(|| {
            let a_max = a.breakdown.total_range.map_or(i32::MIN, |r| r.max);
            let b_max = b.breakdown.total_range.map_or(i32::MIN, |r| r.max);
            b_max.cmp(&a_max)
        })
    });

    theme::surface_frame(pal).inner_margin(14).show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        ui.horizontal_wrapped(|ui| {
            ui.strong("全房总分规则区间 (S = B + r, r ∈ [0, 50])");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(theme::muted(pal, format!("轴范围 [{axis_min}, {axis_max}]")).size(11.5));
            });
        });
        ui.label(
            theme::muted(pal, "深色段为固定项 B，半透明延伸段为 0–50 随机附加项；点击任意行查看逐名差值。").size(11.5),
        );
        ui.add_space(8.0);
        for player in ordered {
            ui.push_id(player.id, |ui| {
                if range_row(
                    ui,
                    pal,
                    player,
                    review,
                    round,
                    winner,
                    *selected == Some(player.id),
                    (axis_min, axis_max),
                ) {
                    *selected = Some(player.id);
                }
            });
            ui.add_space(4.0);
        }
    });
}

#[allow(clippy::too_many_arguments)]
fn range_row(
    ui: &mut egui::Ui,
    pal: Palette,
    player: &PlayerScore,
    review: &AlienSelectionReview,
    round: &RoundAnalysis,
    winner: Option<u32>,
    is_selected: bool,
    bounds: (i32, i32),
) -> bool {
    let is_winner = winner == Some(player.id);
    let comp = ranges::compare(round, player.id, winner);
    let frame = egui::Frame::NONE
        .fill(if is_selected { pal.accent_soft } else { pal.card })
        .stroke(Stroke::new(
            1.0,
            if is_selected { pal.accent } else { pal.border },
        ))
        .corner_radius(8)
        .inner_margin(egui::vec2(10.0, 7.0));

    let response = frame
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal(|ui| {
                let name_w = 152.0_f32.min(ui.available_width() * 0.38);
                ui.allocate_ui_with_layout(
                    egui::vec2(name_w, 30.0),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| {
                        let short = review.player_names.get(&player.id).map_or_else(
                            || format!("#{}", player.id),
                            |n| format!("#{} {n}", player.id),
                        );
                        ui.horizontal(|ui| {
                            ui.add(egui::Label::new(RichText::new(&short).strong().size(13.0)).truncate());
                            if is_winner {
                                ui.label(RichText::new("★").color(pal.emerald).strong());
                            }
                        });
                        ui.label(theme::muted(pal, mmr_short(player)).size(11.0));
                    },
                );
                draw_score_bar(ui, pal, player, comp.verdict, is_winner, bounds);
            });
        })
        .response
        .interact(egui::Sense::click());

    response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(format!(
            "{}\n总分区间：{}",
            mmr_choice_explanation(player),
            score_range(player)
        ))
        .clicked()
}

fn draw_score_bar(
    ui: &mut egui::Ui,
    pal: Palette,
    player: &PlayerScore,
    verdict: Verdict,
    is_winner: bool,
    bounds: (i32, i32),
) {
    let width = ui.available_width().max(80.0);
    let height = 28.0;
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, height), egui::Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, 6.0, pal.bg);

    if player.eligible == Some(false) {
        let reason = player
            .exclusions
            .first()
            .map_or("候选规则排除", |e| e.reason.label());
        painter.rect_stroke(
            rect,
            6.0,
            Stroke::new(1.0, pal.amber.gamma_multiply(0.45)),
            egui::StrokeKind::Middle,
        );
        painter.text(
            rect.left_center() + egui::vec2(8.0, 0.0),
            egui::Align2::LEFT_CENTER,
            format!("不参与本轮 · {reason}"),
            FontId::proportional(11.5),
            pal.amber,
        );
        return;
    }

    let Some(total) = player.breakdown.total_range else {
        painter.text(
            rect.left_center() + egui::vec2(8.0, 0.0),
            egui::Align2::LEFT_CENTER,
            "总分未确定",
            FontId::proportional(11.5),
            pal.muted,
        );
        return;
    };

    let color = if is_winner {
        pal.emerald
    } else if matches!(verdict, Verdict::ImpossibleWin) {
        pal.muted
    } else {
        pal.cyan
    };

    let (axis_min, axis_max) = bounds;
    let span = score_f32(axis_max.saturating_sub(axis_min)).max(1.0);
    let to_x = |v: i32| -> f32 {
        let ratio = (score_f32(v.saturating_sub(axis_min)) / span).clamp(0.0, 1.0);
        rect.left() + ratio * rect.width()
    };

    let left_x = to_x(total.min);
    let right_x = to_x(total.max).max(left_x + 12.0);
    let bar_rect = egui::Rect::from_min_max(
        egui::pos2(left_x, rect.top() + 3.0),
        egui::pos2(right_x, rect.bottom() - 3.0),
    );
    painter.rect_filled(bar_rect, 5.0, color.gamma_multiply(0.24));
    painter.rect_stroke(bar_rect, 5.0, Stroke::new(1.2, color), egui::StrokeKind::Middle);

    let anchor_w = 5.0_f32.min(bar_rect.width());
    let anchor_rect = egui::Rect::from_min_size(bar_rect.min, egui::vec2(anchor_w, bar_rect.height()));
    painter.rect_filled(anchor_rect, 3.0, color);

    let label = interval(total);
    painter.text(
        egui::pos2((left_x + 9.0).min(rect.right() - 48.0), rect.center().y),
        egui::Align2::LEFT_CENTER,
        label,
        FontId::monospace(11.0),
        pal.text,
    );
}

fn inspector_panel(
    ui: &mut egui::Ui,
    pal: Palette,
    round: &RoundAnalysis,
    review: &AlienSelectionReview,
    selected: Option<u32>,
) {
    theme::surface_frame(pal).inner_margin(14).show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        let Some(player) = round.players.iter().find(|p| Some(p.id) == selected) else {
            ui.label(theme::muted(pal, "点击左侧玩家查看详细评分依据。"));
            return;
        };
        let winner = observed_id(review, round.round);
        let comparison = ranges::compare(round, player.id, winner);

        inspector_header(ui, pal, player, review, winner == Some(player.id), comparison.verdict);
        ui.add_space(8.0);

        if player.eligible == Some(false) {
            exclusion_box(ui, pal, player);
        } else {
            factor_chips(ui, pal, player);
            ui.add_space(8.0);
            roll_summary_box(ui, pal, &comparison, player);
            observed_back_inference(ui, pal, &comparison, review, player.id);
            pairwise_table(ui, pal, round, review, player, &comparison);
        }

        ui.add_space(8.0);
        egui::CollapsingHeader::new("完整评分分项表")
            .id_salt(("full_breakdown", player.id))
            .show(ui, |ui| player_breakdown(ui, player));
        warnings(ui, &player.reasons);
    });
}

fn inspector_header(
    ui: &mut egui::Ui,
    pal: Palette,
    player: &PlayerScore,
    review: &AlienSelectionReview,
    is_winner: bool,
    verdict: Verdict,
) {
    ui.horizontal_wrapped(|ui| {
        ui.label(
            RichText::new(player_label(player.id, &review.player_names))
                .size(18.0)
                .strong(),
        );
        if is_winner {
            theme::pill(ui, "录像当选", pal.emerald);
        }
        theme::pill(ui, verdict_label(verdict), verdict_color(pal, verdict));
    });
    ui.label(theme::muted(pal, mmr_choice_explanation(player)).size(12.0));
}

fn exclusion_box(ui: &mut egui::Ui, pal: Palette, player: &PlayerScore) {
    theme::card_frame(pal)
        .stroke(Stroke::new(1.0, pal.amber.gamma_multiply(0.5)))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.colored_label(pal.amber, RichText::new("不参与本轮竞选的原因").strong());
            if player.exclusions.is_empty() {
                ui.label("具体排除原因未确定，不能由未报名或扣分反推。");
            }
            for exc in &player.exclusions {
                ui.label(RichText::new(exc.reason.label()).strong());
                ui.label(theme::muted(pal, &exc.detail).size(12.0));
            }
        });
}

fn factor_chips(ui: &mut egui::Ui, pal: Palette, player: &PlayerScore) {
    let b = &player.breakdown;
    let chips = [
        ("报名加成", contribution_short(b.preference_bonus), pal.emerald),
        ("MMR 距离", signed_range(b.mmr_penalty), pal.danger),
        ("固定项 B", number(b.fixed_range), pal.cyan),
        ("总分区间", score_range(player), pal.accent),
    ];
    ui.columns(2, |cols| {
        for (idx, (label, value, color)) in chips.into_iter().enumerate() {
            if let Some(col) = cols.get_mut(idx % 2) {
                theme::card_frame(pal).inner_margin(9).show(col, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.label(theme::muted(pal, label).size(11.0));
                    ui.label(RichText::new(value).color(color).strong().monospace().size(14.0));
                });
                col.add_space(4.0);
            }
        }
    });
}

fn roll_summary_box(
    ui: &mut egui::Ui,
    pal: Palette,
    comparison: &ComparisonAnalysis,
    player: &PlayerScore,
) {
    theme::card_frame(pal).inner_margin(10).show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        let possible = comparison.possible_roll.map_or_else(
            || {
                if matches!(comparison.verdict, Verdict::ImpossibleWin) {
                    "空集（0–50 内无法胜出）".into()
                } else {
                    "未确定".into()
                }
            },
            interval,
        );
        let guaranteed = comparison.guaranteed_roll.map_or_else(
            || "无绝对保证区间".into(),
            interval,
        );
        ui.horizontal(|ui| {
            ui.label(theme::muted(pal, "当选必要 r 区间：").size(12.0));
            ui.label(RichText::new(possible).monospace().strong().size(12.5));
        });
        ui.horizontal(|ui| {
            ui.label(theme::muted(pal, "保证胜出 r 区间：").size(12.0));
            ui.label(RichText::new(guaranteed).monospace().strong().size(12.5));
        });
        if player.eligible.is_none() {
            ui.colored_label(pal.amber, "候选身份信息不全，无法确认是否进入本轮计分。");
        }
        warnings(ui, &comparison.reasons);
    });
}

fn observed_back_inference(
    ui: &mut egui::Ui,
    pal: Palette,
    comparison: &ComparisonAnalysis,
    review: &AlienSelectionReview,
    player_id: u32,
) {
    let Some(obs) = comparison.observed_constraint.as_ref() else {
        return;
    };
    ui.add_space(8.0);
    theme::card_frame(pal)
        .stroke(Stroke::new(
            1.0,
            if obs.conflict { pal.danger } else { pal.emerald.gamma_multiply(0.5) },
        ))
        .inner_margin(10)
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.label(RichText::new("由录像当选事实反推").strong().size(13.0));
            if obs.conflict {
                ui.colored_label(
                    pal.danger,
                    "当前区间与录像当选结果冲突，请核查缺失输入或开局状态。",
                );
            } else {
                ui.label(
                    theme::muted(
                        pal,
                        format!(
                            "当选者 {} 必要附加项：{}",
                            player_label(obs.winner_id, &review.player_names),
                            number(obs.winner_roll)
                        ),
                    )
                    .size(12.0),
                );
                if obs.winner_id != player_id {
                    ui.label(
                        theme::muted(
                            pal,
                            format!("该事实下本人附加项范围：{}", number(obs.selected_player_roll)),
                        )
                        .size(12.0),
                    );
                    if let Some(req) = obs.winner_required_difference {
                        ui.label(
                            theme::muted(pal, format!("需满足 r当选者 − r本人 ≥ {}", interval(req)))
                                .monospace()
                                .size(11.5),
                        );
                    }
                }
            }
            warnings(ui, &obs.reasons);
        });
}

fn pairwise_table(
    ui: &mut egui::Ui,
    pal: Palette,
    round: &RoundAnalysis,
    review: &AlienSelectionReview,
    player: &PlayerScore,
    comparison: &ComparisonAnalysis,
) {
    if comparison.pairwise.is_empty() {
        return;
    }
    ui.add_space(10.0);
    ui.horizontal(|ui| {
        ui.strong("逐名胜出门槛");
        ui.label(theme::muted(pal, "(r本人 − r对手 ∈ [−50, 50] · 同分保留编号小者)").size(11.0));
    });
    ui.add_space(4.0);
    egui::Grid::new(("pairwise_grid", player.id))
        .striped(true)
        .min_row_height(24.0)
        .spacing([10.0, 4.0])
        .show(ui, |ui| {
            ui.label(theme::muted(pal, "对手").size(11.5));
            ui.label(theme::muted(pal, "对手固定项").size(11.5));
            ui.label(theme::muted(pal, "胜出门槛").size(11.5));
            ui.label(theme::muted(pal, "判定").size(11.5));
            ui.end_row();
            for opp in &comparison.pairwise {
                let name = review
                    .player_names
                    .get(&opp.opponent_id)
                    .map_or_else(|| format!("#{}", opp.opponent_id), |n| format!("#{} {n}", opp.opponent_id));
                let other_b = round
                    .players
                    .iter()
                    .find(|p| p.id == opp.opponent_id)
                    .map_or_else(|| "—".into(), |p| number(p.breakdown.fixed_range));
                let req = opp
                    .required_difference
                    .map_or_else(|| "未定".into(), |r| format!("≥ {}", interval(r)));
                let (rel_text, rel_color) = match opp.relation {
                    PairwiseRelation::Guaranteed => ("必定压过", pal.emerald),
                    PairwiseRelation::Impossible => ("无法压过", pal.danger),
                    PairwiseRelation::Conditional => ("需满足差值", pal.cyan),
                    PairwiseRelation::Unknown => ("条件未齐", pal.amber),
                };
                ui.add(egui::Label::new(RichText::new(name).size(12.0)).truncate());
                ui.label(RichText::new(other_b).monospace().size(12.0));
                ui.label(RichText::new(req).monospace().size(12.0));
                ui.label(RichText::new(rel_text).color(rel_color).size(12.0).strong());
                ui.end_row();
            }
        });
}

fn round_notes(ui: &mut egui::Ui, pal: Palette, round: &RoundAnalysis) {
    if round.reasons.is_empty() && round.fixed_order.is_none() {
        return;
    }
    ui.add_space(8.0);
    egui::CollapsingHeader::new("本轮筛选、回退与评分说明").show(ui, |ui| {
        warnings(ui, &round.reasons);
        if round.fixed_order.is_some() {
            ui.label(theme::muted(
                pal,
                "固定项排序只是比较的一部分；是否能反超还取决于附加项差值及同分顺序。",
            ));
        }
    });
}

fn review_notes(
    ui: &mut egui::Ui,
    pal: Palette,
    review: &AlienSelectionReview,
    analysis: &SelectionAnalysis,
) {
    ui.add_space(8.0);
    ui.collapsing("规则口径与不确定项说明", |ui| {
        ui.label(theme::muted(
            pal,
            "房间目标以全房 HMMR 均值为基础；主宰胜场 + 继任者胜场 ≥ 5 使用 AMMR，否则使用 HMMR。差距每满 10 点扣 1 分，报名 +100 仅对候选生效，整数附加项 r ∈ [0, 50] 未记录实际值。",
        ));
        warnings(ui, &analysis.reasons);
        warnings(ui, &review.notes);
    });
}

fn resolve_player(state: &mut ReviewState, round: &RoundAnalysis, winner: Option<u32>) {
    if !round.players.iter().any(|p| Some(p.id) == state.player) {
        state.player = winner
            .filter(|id| round.players.iter().any(|p| p.id == *id))
            .or_else(|| round.players.first().map(|p| p.id));
    }
}

fn player_label(id: u32, names: &BTreeMap<u32, String>) -> String {
    names.get(&id).map_or_else(
        || format!("玩家 {id}（姓名未映射）"),
        |name| format!("玩家 {id} · {name}"),
    )
}

fn round_role(round: u8) -> &'static str {
    if round == 1 {
        "最初的异形主宰"
    } else {
        "最初的异形继任者"
    }
}

fn observed_id(review: &AlienSelectionReview, round: u8) -> Option<u32> {
    review
        .observed
        .iter()
        .find(|obs| obs.role == round_role(round))
        .map(|obs| obs.player_id)
}

fn score_f32(value: i32) -> f32 {
    let clamped = value.clamp(i32::from(i16::MIN), i32::from(i16::MAX));
    f32::from(i16::try_from(clamped).unwrap_or(0))
}

fn availability(value: Availability) -> &'static str {
    match value {
        Availability::CompleteRanges => "规则区间可比较",
        Availability::Partial => "可核实部分因素",
        Availability::Insufficient => "信息不足",
    }
}

fn verdict_label(verdict: Verdict) -> &'static str {
    match verdict {
        Verdict::GuaranteedWin => "区间内保证当选",
        Verdict::ImpossibleWin => "区间内必定落选",
        Verdict::Conditional => "取决于附加项差值",
        Verdict::Incomplete => "信息不足",
        Verdict::Excluded => "候选规则排除",
        Verdict::Conflict => "与录像事实冲突",
    }
}

fn verdict_color(pal: Palette, verdict: Verdict) -> Color32 {
    match verdict {
        Verdict::GuaranteedWin => pal.emerald,
        Verdict::Conditional => pal.cyan,
        Verdict::ImpossibleWin => pal.muted,
        Verdict::Conflict => pal.danger,
        Verdict::Incomplete | Verdict::Excluded => pal.amber,
    }
}

fn number(value: Option<ScoreRange>) -> String {
    value.map_or_else(|| "未确定".into(), interval)
}

fn interval(value: ScoreRange) -> String {
    if value.min == value.max {
        value.min.to_string()
    } else {
        format!("[{}, {}]", value.min, value.max)
    }
}

fn signed_range(value: Option<ScoreRange>) -> String {
    value.map_or_else(
        || "未确定".into(),
        |r| {
            if r.min == r.max {
                format!("{:+}", r.min)
            } else {
                format!("[{:+}, {:+}]", r.min, r.max)
            }
        },
    )
}

fn contribution(value: Option<i32>, amount: i32) -> String {
    value.map_or_else(
        || format!("[{:+}, {:+}]（未知）", amount.min(0), amount.max(0)),
        |v| format!("{v:+}"),
    )
}

fn contribution_short(value: Option<i32>) -> String {
    value.map_or_else(|| "未知".into(), |v| format!("{v:+}"))
}

fn mmr_short(player: &PlayerScore) -> String {
    let tag = match player.mmr_source {
        Some(MmrSource::Human) => "HMMR",
        Some(MmrSource::Alien) => "AMMR",
        None => "MMR?",
    };
    format!("{tag} {}", number(player.used_mmr))
}

fn score_range(player: &PlayerScore) -> String {
    if player.eligible == Some(false) {
        return "不适用".into();
    }
    player
        .breakdown
        .total_range
        .map_or_else(|| "未确定".into(), interval)
}

fn player_breakdown(ui: &mut egui::Ui, player: &PlayerScore) {
    let b = &player.breakdown;
    egui::Grid::new(("score_factors_v2", player.id))
        .striped(true)
        .min_row_height(22.0)
        .spacing([18.0, 4.0])
        .show(ui, |ui| {
            ui.label("MMR 差距项");
            ui.label(signed_range(b.mmr_penalty));
            ui.end_row();
            for (label, value, amount) in [
                ("报名项", b.preference_bonus, 100),
                ("降优先级项", b.deprioritized_penalty, -25),
                ("上局离开项", b.left_penalty, -100),
                ("新角色项", b.new_role_penalty, -250),
                ("异形主宰限制项", b.host_ban_penalty, -5000),
                ("新玩家项", b.new_player_penalty, -5000),
                ("额外条件项", b.requirement_penalty, -200),
            ] {
                ui.label(label);
                ui.label(contribution(value, amount));
                ui.end_row();
            }
            ui.strong("固定项合计 B");
            ui.strong(number(b.fixed_range));
            ui.end_row();
            ui.label("整数附加项 r");
            ui.label(if player.eligible == Some(false) {
                "不适用"
            } else {
                "[0, 50]（未记录）"
            });
            ui.end_row();
            ui.strong("总分规则区间 B + r");
            ui.strong(score_range(player));
            ui.end_row();
        });
}
