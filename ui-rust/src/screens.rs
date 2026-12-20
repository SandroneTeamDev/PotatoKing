use crate::app::{App, VERSION};
use crate::model::{ChatMessage, FlowEntry, MessageAuthor, ModelBucket, SessionBucket, UsagePoint};
use crate::text::{error_label, format_cost, format_count, format_duration, format_percent, format_relative, now_ms, short_id, status, tr, Language};
use crate::theme::{SurfaceEffect, ThemeMode};
use crate::widgets;
use eframe::egui::{self, Align, Color32, Layout, RichText, ScrollArea, Stroke, TextEdit, TextStyle, Vec2};
use serde_json::Value;

pub fn chat(ui: &mut egui::Ui, app: &mut App, compact: bool) {
    let palette = app.palette;
    let language = app.saved.language;
    ui.horizontal_wrapped(|ui| {
        widgets::status_dot(ui, app.snapshot.connected, &palette);
        ui.label(if app.snapshot.connected {
            tr(language, "引擎在线", "Engine online")
        } else {
            tr(language, "引擎离线", "Engine offline")
        });
        widgets::pill(
            ui,
            if app.snapshot.model_configured {
                tr(language, "模型已配置", "Model configured")
            } else {
                tr(language, "请先配置模型", "Configure a model first")
            },
            palette.primary_container,
            palette.text,
        );
        widgets::pill(
            ui,
            &format!("{} {}", app.snapshot.workers.len(), tr(language, "执行体", "workers")),
            palette.card_high,
            palette.text,
        );
        if !app.snapshot.watchdog.healthy {
            widgets::pill(ui, tr(language, "看门狗告警", "Watchdog alert"), palette.error, palette.card);
        }
    });
    ui.add_space(8.0);
    let messages = app.messages.clone();
    let available = (ui.available_height() - 150.0).max(180.0);
    ScrollArea::vertical()
        .id_salt("chat-scroll")
        .stick_to_bottom(true)
        .max_height(available)
        .auto_shrink([false, false])
        .show(ui, |ui| {
            if messages.is_empty() {
                widgets::empty(
                    ui,
                    tr(language, "从一个任务开始", "Start with a task"),
                    tr(
                        language,
                        "Router 会分派隔离的 Worker，事件和用量会保留在本机。",
                        "The Router dispatches isolated Workers. Events and usage stay on this device.",
                    ),
                    &palette,
                );
                ui.horizontal_wrapped(|ui| {
                    let prompts = [
                        tr(language, "检查当前工作区", "Inspect the current workspace"),
                        tr(language, "总结最近的执行状态", "Summarize recent execution state"),
                        tr(language, "创建并验证一个文件", "Create and verify a file"),
                    ];
                    for prompt in prompts {
                        if widgets::secondary_button(ui, prompt, &palette).clicked() {
                            app.input = prompt.to_string();
                        }
                    }
                });
            }
            for message in messages {
                message_card(ui, app, &message, compact);
            }
        });
    ui.add_space(8.0);
    widgets::card(ui, &palette, |ui| {
        ui.horizontal(|ui| {
            ui.label(RichText::new(tr(language, "新任务", "New task")).strong());
            if app.busy {
                ui.spinner();
                widgets::caption(ui, tr(language, "正在提交", "Submitting"), &palette);
            }
        });
        let editor = TextEdit::multiline(&mut app.input)
            .desired_rows(if compact { 3 } else { 2 })
            .desired_width(f32::INFINITY)
            .hint_text(tr(language, "描述任务；Ctrl + Enter 发送", "Describe a task; Ctrl + Enter to send"))
            .frame(false);
        let response = ui.add(editor);
        let command_enter = response.has_focus()
            && ui.input(|input| input.key_pressed(egui::Key::Enter) && input.modifiers.command);
        ui.horizontal(|ui| {
            widgets::caption(
                ui,
                format!("{} {}", app.input.chars().count(), tr(language, "字符", "characters")),
                &palette,
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui
                    .add_enabled(!app.busy && !app.input.trim().is_empty(), egui::Button::new(tr(language, "发送", "Send")).fill(palette.primary))
                    .clicked()
                    || command_enter
                {
                    app.send();
                }
            });
        });
    });
}

fn message_card(ui: &mut egui::Ui, app: &mut App, message: &ChatMessage, compact: bool) {
    let palette = app.palette;
    let language = app.saved.language;
    let is_user = matches!(message.author, MessageAuthor::User);
    let fill = if is_user { palette.primary_container } else { palette.card };
    let width = if compact { ui.available_width() } else { (ui.available_width() * 0.86).min(900.0) };
    let layout = if is_user {
        Layout::right_to_left(Align::TOP)
    } else {
        Layout::left_to_right(Align::TOP)
    };
    ui.with_layout(layout, |ui| {
        egui::Frame::none()
            .fill(fill)
            .stroke(Stroke::new(1.0_f32, palette.border))
            .rounding(14.0)
            .inner_margin(egui::Margin::same(13.0))
            .outer_margin(egui::Margin::symmetric(0.0, 4.0))
            .show(ui, |ui| {
                ui.set_max_width(width);
                ui.horizontal(|ui| {
                    ui.label(RichText::new(if is_user {
                        tr(language, "你", "You")
                    } else {
                        "PotatoKing"
                    }).strong());
                    if !message.status.is_empty() {
                        widgets::pill(
                            ui,
                            &status(language, &message.status),
                            palette.card_high,
                            palette.muted,
                        );
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        widgets::mono(ui, format_relative(message.timestamp, now_ms()), &palette);
                    });
                });
                ui.add_space(4.0);
                ui.label(&message.text);
                if !message.detail.is_empty() {
                    let id = message.id.clone();
                    let open = app.expanded.contains(&id);
                    if ui
                        .link(if open {
                            tr(language, "收起详情", "Hide details")
                        } else {
                            tr(language, "工具参数与结果", "Arguments and result")
                        })
                        .clicked()
                    {
                        if open {
                            app.expanded.remove(&id);
                        } else {
                            app.expanded.insert(id);
                        }
                    }
                    if open {
                        code_block(ui, &message.detail, &palette, 250.0);
                    }
                }
            });
    });
}

pub fn flows(ui: &mut egui::Ui, app: &mut App, _compact: bool) {
    let palette = app.palette;
    let language = app.saved.language;
    let flows = app.snapshot.flows.clone();
    let mut kinds: Vec<String> = flows.iter().map(|flow| flow.kind.clone()).collect();
    kinds.sort();
    kinds.dedup();
    ui.horizontal_wrapped(|ui| {
        ui.label(tr(language, "筛选", "Filter"));
        ui.add(TextEdit::singleline(&mut app.flow_filter).hint_text(tr(language, "搜索事件或参数", "Search events or arguments")).desired_width(220.0));
        egui::ComboBox::from_id_salt("flow-kind")
            .selected_text(if app.flow_kind.is_empty() {
                tr(language, "全部类型", "All types")
            } else {
                &app.flow_kind
            })
            .show_ui(ui, |ui| {
                if ui.selectable_label(app.flow_kind.is_empty(), tr(language, "全部类型", "All types")).clicked() {
                    app.flow_kind.clear();
                }
                for kind in &kinds {
                    if ui.selectable_label(app.flow_kind == *kind, status(language, kind)).clicked() {
                        app.flow_kind = kind.clone();
                    }
                }
            });
        if widgets::secondary_button(ui, tr(language, "导出时间线", "Export timeline"), &palette).clicked() {
            let path = app.data_dir.join("exports").join(format!("flows-{}.json", now_ms()));
            let result = std::fs::create_dir_all(path.parent().unwrap())
                .map_err(|error| error.to_string())
                .and_then(|_| serde_json::to_string_pretty(&flows).map_err(|error| error.to_string()))
                .and_then(|text| std::fs::write(&path, text).map_err(|error| error.to_string()));
            app.export_notice = match result {
                Ok(_) => format!("{} {}", tr(language, "已导出", "Exported"), path.display()),
                Err(error) => error,
            };
        }
    });
    if !app.export_notice.is_empty() {
        widgets::caption(ui, &app.export_notice, &palette);
    }
    ui.add_space(6.0);
    let needle = app.flow_filter.to_lowercase();
    let selected_kind = app.flow_kind.clone();
    let filtered: Vec<FlowEntry> = flows
        .into_iter()
        .rev()
        .filter(|flow| selected_kind.is_empty() || flow.kind == selected_kind)
        .filter(|flow| {
            needle.is_empty()
                || flow.label.to_lowercase().contains(&needle)
                || flow.data.to_string().to_lowercase().contains(&needle)
        })
        .collect();
    if filtered.is_empty() {
        widgets::empty(
            ui,
            tr(language, "没有匹配的事件", "No matching events"),
            tr(language, "新 Trigger、Router 决策和工具调用会出现在这里。", "New Triggers, Router decisions and tool calls will appear here."),
            &palette,
        );
        return;
    }
    ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        for flow in filtered {
            let color = flow_color(&flow.kind, &palette);
            widgets::card(ui, &palette, |ui| {
                ui.horizontal_wrapped(|ui| {
                    let (rect, _) = ui.allocate_exact_size(Vec2::splat(10.0), egui::Sense::hover());
                    ui.painter().circle_filled(rect.center(), 4.0, color);
                    ui.label(RichText::new(status(language, &flow.kind)).color(color).strong());
                    ui.label(&flow.label);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        widgets::mono(ui, format_relative(flow.timestamp, now_ms()), &palette);
                    });
                });
                egui::CollapsingHeader::new(tr(language, "参数与结果", "Arguments and result"))
                    .id_salt(format!("flow-{}", flow.id))
                    .show(ui, |ui| {
                        widgets::key_value(ui, "id", &flow.id, &palette);
                        widgets::key_value(ui, "timestamp", &flow.timestamp.to_string(), &palette);
                        code_block(ui, &pretty(&flow.data), &palette, 300.0);
                    });
            });
        }
    });
}

pub fn usage(ui: &mut egui::Ui, app: &mut App, compact: bool) {
    let palette = app.palette;
    let language = app.saved.language;
    ui.horizontal_wrapped(|ui| {
        for (wire, zh, en) in [
            ("today", "今天", "Today"),
            ("7d", "7 天", "7 days"),
            ("30d", "30 天", "30 days"),
            ("all", "全部", "All time"),
        ] {
            if widgets::selectable_tab(ui, tr(language, zh, en), app.saved.usage_range == wire, &palette).clicked() {
                app.saved.usage_range = wire.to_string();
                app.mark_dirty();
                app.load_usage();
            }
        }
        egui::ComboBox::from_id_salt("usage-granularity")
            .selected_text(match app.saved.granularity.as_str() {
                "hour" => tr(language, "按小时", "Hourly"),
                "week" => tr(language, "按周", "Weekly"),
                _ => tr(language, "按天", "Daily"),
            })
            .show_ui(ui, |ui| {
                for (wire, zh, en) in [("hour", "按小时", "Hourly"), ("day", "按天", "Daily"), ("week", "按周", "Weekly")] {
                    if ui.selectable_label(app.saved.granularity == wire, tr(language, zh, en)).clicked() {
                        app.saved.granularity = wire.to_string();
                        app.mark_dirty();
                        app.load_usage();
                    }
                }
            });
        if widgets::secondary_button(ui, tr(language, "刷新", "Refresh"), &palette).clicked() {
            app.load_usage();
        }
        if widgets::secondary_button(ui, "CSV", &palette).clicked() {
            app.export_usage("csv".to_string());
        }
        if widgets::secondary_button(ui, "JSON", &palette).clicked() {
            app.export_usage("json".to_string());
        }
        if app.usage_loading {
            ui.spinner();
        }
    });
    if !app.export_notice.is_empty() {
        widgets::caption(ui, &app.export_notice, &palette);
    }
    if !app.usage_error.is_empty() {
        widgets::card(ui, &palette, |ui| {
            ui.colored_label(palette.error, tr(language, "用量不可用", "Usage unavailable"));
            ui.label(&app.usage_error);
            if widgets::secondary_button(ui, tr(language, "重试", "Retry"), &palette).clicked() {
                app.load_usage();
            }
        });
    }
    let Some(summary) = app.usage.clone() else {
        widgets::empty(
            ui,
            tr(language, "正在收集用量", "Collecting usage"),
            tr(language, "首次打开会读取本地账本。", "The first view reads the local ledger."),
            &palette,
        );
        return;
    };
    if summary.is_empty() {
        widgets::empty(
            ui,
            tr(language, "暂无用量记录", "No usage recorded"),
            tr(language, "注册模型并提交任务后，这里会显示真实 token 与成本。", "Register a model and submit a task to see real tokens and costs."),
            &palette,
        );
    } else {
        ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            usage_metrics(ui, &summary, app, compact);
            widgets::card(ui, &palette, |ui| {
                widgets::section_title(
                    ui,
                    tr(language, "趋势", "Trend"),
                    tr(language, "输入、输出与缓存 Token", "Input, output and cached tokens"),
                    &palette,
                );
                widgets::inline_legend(
                    ui,
                    &[
                        (tr(language, "输入", "Input"), palette.primary),
                        (tr(language, "输出", "Output"), palette.tertiary),
                        (tr(language, "缓存", "Cache"), palette.secondary),
                    ],
                );
                widgets::stacked_bars(ui, &summary.by_point, &palette, 220.0);
            });
            ui.columns(2, |columns| {
                columns[0].vertical(|ui| {
                    widgets::card(ui, &palette, |ui| {
                        widgets::section_title(
                            ui,
                            tr(language, "上下文构成", "Context composition"),
                            tr(language, "提示、补全、缓存读、缓存写", "Prompt, completion, cache read and write"),
                            &palette,
                        );
                        widgets::donut(
                            ui,
                            &[
                                (tr(language, "输入", "Input").to_string(), summary.composition.input as f64, palette.primary),
                                (tr(language, "输出", "Output").to_string(), summary.composition.output as f64, palette.tertiary),
                                (tr(language, "缓存读", "Cache read").to_string(), summary.composition.cache_read as f64, palette.secondary),
                                (tr(language, "缓存写", "Cache write").to_string(), summary.composition.cache_write as f64, palette.warning),
                            ],
                            &palette,
                        );
                    });
                });
                columns[1].vertical(|ui| {
                    widgets::card(ui, &palette, |ui| {
                        widgets::section_title(
                            ui,
                            tr(language, "费用明细", "Cost breakdown"),
                            tr(language, "标准价与实收估算", "Standard and billed estimate"),
                            &palette,
                        );
                        widgets::key_value(ui, tr(language, "提示", "Prompt"), &format_cost(summary.cost_breakdown.input), &palette);
                        widgets::key_value(ui, tr(language, "补全", "Completion"), &format_cost(summary.cost_breakdown.output), &palette);
                        widgets::key_value(ui, tr(language, "缓存读", "Cache read"), &format_cost(summary.cost_breakdown.cache_read), &palette);
                        widgets::key_value(ui, tr(language, "缓存写", "Cache write"), &format_cost(summary.cost_breakdown.cache_write), &palette);
                        ui.separator();
                        widgets::key_value(ui, tr(language, "标准价", "Standard"), &format_cost(summary.totals.bucket.cost), &palette);
                        widgets::key_value(ui, tr(language, "实收", "Billed"), &format_cost(summary.totals.bucket.actual_cost), &palette);
                    });
                });
            });
            widgets::card(ui, &palette, |ui| {
                widgets::section_title(
                    ui,
                    tr(language, "活动", "Activity"),
                    tr(language, "每日请求数，最近 12 周", "Requests per day, last 12 weeks"),
                    &palette,
                );
                widgets::heatmap(ui, &summary.heatmap, &palette);
            });
            model_table(ui, &summary.by_model, summary.totals.bucket.tokens, app);
            role_table(ui, &summary.by_role, summary.totals.bucket.tokens, app);
            ui.columns(2, |columns| {
                columns[0].vertical(|ui| {
                    let tools = app.usage_tools.clone();
                    widgets::card(ui, &palette, |ui| {
                        widgets::section_title(ui, tr(language, "工具用量", "Tool usage"), "", &palette);
                        egui::Grid::new("tools-grid").striped(true).show(ui, |ui| {
                            widgets::caption(ui, tr(language, "工具", "Tool"), &palette);
                            widgets::caption(ui, tr(language, "调用", "Calls"), &palette);
                            widgets::caption(ui, tr(language, "失败", "Failed"), &palette);
                            widgets::caption(ui, tr(language, "平均", "Average"), &palette);
                            ui.end_row();
                            for tool in tools {
                                ui.label(tool.tool);
                                ui.label(tool.calls.to_string());
                                ui.label(tool.failures.to_string());
                                ui.label(format!("{}ms", tool.avg_duration_ms));
                                ui.end_row();
                            }
                        });
                    });
                });
                columns[1].vertical(|ui| {
                    widgets::card(ui, &palette, |ui| {
                        widgets::section_title(ui, tr(language, "失败分类", "Failures"), "", &palette);
                        for entry in &summary.by_error {
                            widgets::key_value(
                                ui,
                                &error_label(language, &entry.category),
                                &entry.requests.to_string(),
                                &palette,
                            );
                        }
                    });
                });
            });
            session_table(ui, &summary.by_session, app, compact);
        });
    }
}

fn usage_metrics(ui: &mut egui::Ui, summary: &crate::model::UsageSummary, app: &App, compact: bool) {
    let palette = app.palette;
    let language = app.saved.language;
    let metrics = [
        (tr(language, "Token", "Tokens"), format_count(summary.totals.bucket.tokens), format!("{} in · {} out", format_count(summary.totals.bucket.tokens_in), format_count(summary.totals.bucket.tokens_out))),
        (tr(language, "费用", "Cost"), format_cost(summary.totals.bucket.actual_cost), if summary.totals.priced { tr(language, "实收估算", "Billed estimate").to_string() } else { tr(language, "含未定价模型", "Includes unpriced models").to_string() }),
        (tr(language, "调用", "Calls"), summary.totals.bucket.requests.to_string(), tr(language, "模型调用", "Model calls").to_string()),
        (tr(language, "会话", "Sessions"), summary.sessions().to_string(), tr(language, "有活动", "With activity").to_string()),
        (tr(language, "缓存命中率", "Cache hit rate"), format_percent(summary.cache_rate()), format!("{} cached", format_count(summary.composition.cache_read))),
        (tr(language, "成功率", "Success rate"), format_percent(summary.success_rate()), format!("{} failures", summary.totals.bucket.failures)),
        (tr(language, "平均延迟", "Average latency"), format!("{:.0}ms", summary.average_latency()), tr(language, "按调用加权", "Call weighted").to_string()),
        (tr(language, "单次 Token", "Tokens per call"), format!("{:.0}", summary.tokens_per_call()), tr(language, "每次调用", "Per call").to_string()),
    ];
    let columns = if compact { 2 } else { 4 };
    egui::Grid::new("usage-kpis").num_columns(columns).spacing(Vec2::new(6.0, 6.0)).show(ui, |ui| {
        for (index, (label, value, detail)) in metrics.iter().enumerate() {
            widgets::metric(ui, label, value, detail, &palette);
            if (index + 1) % columns == 0 {
                ui.end_row();
            }
        }
    });
}

fn model_table(ui: &mut egui::Ui, models: &[ModelBucket], total_tokens: u64, app: &App) {
    let palette = app.palette;
    let language = app.saved.language;
    widgets::card(ui, &palette, |ui| {
        widgets::section_title(ui, tr(language, "按模型", "By model"), tr(language, "占已记录 Token 的比例", "Share of recorded tokens"), &palette);
        ScrollArea::horizontal().show(ui, |ui| {
            egui::Grid::new("models-grid").striped(true).show(ui, |ui| {
                for label in [tr(language, "模型", "Model"), tr(language, "服务商", "Provider"), tr(language, "调用", "Calls"), tr(language, "Token", "Tokens"), tr(language, "占比", "Share"), tr(language, "费用", "Cost")] {
                    widgets::caption(ui, label, &palette);
                }
                ui.end_row();
                for model in models {
                    ui.label(&model.model);
                    ui.label(&model.provider);
                    ui.label(model.bucket.requests.to_string());
                    ui.label(format_count(model.bucket.tokens));
                    let share = if total_tokens > 0 { model.bucket.tokens as f32 / total_tokens as f32 } else { 0.0 };
                    widgets::progress(ui, share, palette.primary, &palette);
                    ui.label(format_cost(model.bucket.actual_cost));
                    ui.end_row();
                }
            });
        });
    });
}

fn role_table(ui: &mut egui::Ui, roles: &[UsagePoint], total_tokens: u64, app: &App) {
    let palette = app.palette;
    let language = app.saved.language;
    widgets::card(ui, &palette, |ui| {
        widgets::section_title(ui, tr(language, "按角色", "By role"), tr(language, "路由、执行体、看门狗与子代理", "Router, worker, watchdog and subagent"), &palette);
        for role in roles {
            ui.horizontal(|ui| {
                ui.set_min_width(ui.available_width());
                ui.label(status(language, &role.label));
                ui.label(format_count(role.bucket.tokens));
                let share = if total_tokens > 0 { role.bucket.tokens as f32 / total_tokens as f32 } else { 0.0 };
                widgets::progress(ui, share, palette.tertiary, &palette);
                ui.label(format_cost(role.bucket.actual_cost));
            });
        }
    });
}

fn session_table(ui: &mut egui::Ui, sessions: &[SessionBucket], app: &mut App, compact: bool) {
    let palette = app.palette;
    let language = app.saved.language;
    widgets::card(ui, &palette, |ui| {
        widgets::section_title(ui, tr(language, "会话", "Sessions"), tr(language, "点击会话查看本地持久化记录", "Select a session to inspect its local record"), &palette);
        ui.add(TextEdit::singleline(&mut app.session_filter).hint_text(tr(language, "筛选会话、角色或模型", "Filter session, role or model")).desired_width(f32::INFINITY));
        let needle = app.session_filter.to_lowercase();
        let filtered: Vec<SessionBucket> = sessions
            .iter()
            .filter(|entry| {
                needle.is_empty()
                    || entry.session_id.to_lowercase().contains(&needle)
                    || entry.role.to_lowercase().contains(&needle)
                    || entry.models.join(" ").to_lowercase().contains(&needle)
            })
            .cloned()
            .collect();
        ScrollArea::vertical().max_height(if compact { 360.0 } else { 480.0 }).show(ui, |ui| {
            for entry in filtered {
                egui::Frame::none()
                    .fill(palette.card_high)
                    .rounding(9.0)
                    .inner_margin(egui::Margin::same(10.0))
                    .outer_margin(egui::Margin::symmetric(0.0, 3.0))
                    .show(ui, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            if ui.link(short_id(&entry.session_id, 24)).clicked() {
                                app.inspect_session(entry.session_id.clone());
                            }
                            widgets::pill(ui, &status(language, &entry.role), palette.primary_container, palette.text);
                            ui.label(entry.models.join(", "));
                            ui.label(format!("{} calls", entry.bucket.requests));
                            ui.label(format!("{} tokens", format_count(entry.bucket.tokens)));
                            ui.label(format_cost(entry.bucket.actual_cost));
                            ui.label(format_relative(entry.last_activity, now_ms()));
                        });
                    });
            }
        });
        if !app.session_detail.is_null() {
            ui.separator();
            code_block(ui, &pretty(&app.session_detail), &palette, 340.0);
        }
    });
}

pub fn settings(ui: &mut egui::Ui, app: &mut App, compact: bool) {
    let palette = app.palette;
    let language = app.saved.language;
    ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        widgets::card(ui, &palette, |ui| {
            widgets::section_title(ui, tr(language, "本地运行时", "Local runtime"), tr(language, "状态与计算都保留在这台设备", "State and computation remain on this device"), &palette);
            ui.horizontal_wrapped(|ui| {
                widgets::status_dot(ui, app.snapshot.connected, &palette);
                ui.label(if app.snapshot.connected { "online" } else { "offline" });
                widgets::pill(ui, &format_duration(app.snapshot.uptime_ms), palette.card_high, palette.text);
                widgets::pill(ui, &format!("{} workers", app.snapshot.workers.len()), palette.card_high, palette.text);
                widgets::pill(ui, &format!("{} events", app.snapshot.flows.len()), palette.card_high, palette.text);
            });
            widgets::caption(ui, &app.status, &palette);
        });
        widgets::card(ui, &palette, |ui| {
            widgets::section_title(ui, tr(language, "外观", "Appearance"), tr(language, "Material 3 品牌色与自适应密度", "Material 3 brand color and adaptive density"), &palette);
            ui.horizontal_wrapped(|ui| {
                ui.label(tr(language, "语言", "Language"));
                if widgets::selectable_tab(ui, "中文", app.saved.language == Language::Chinese, &palette).clicked() {
                    app.saved.language = Language::Chinese;
                    app.mark_dirty();
                }
                if widgets::selectable_tab(ui, "English", app.saved.language == Language::English, &palette).clicked() {
                    app.saved.language = Language::English;
                    app.mark_dirty();
                }
            });
            ui.horizontal_wrapped(|ui| {
                ui.label(tr(language, "主题", "Theme"));
                for (mode, label) in [(ThemeMode::System, tr(language, "跟随系统", "System")), (ThemeMode::Light, tr(language, "浅色", "Light")), (ThemeMode::Dark, tr(language, "深色", "Dark"))] {
                    if widgets::selectable_tab(ui, label, app.saved.theme == mode, &palette).clicked() {
                        app.saved.theme = mode;
                        app.mark_dirty();
                    }
                }
            });
            ui.horizontal(|ui| {
                ui.label(tr(language, "字体缩放", "Font scale"));
                if ui.add(egui::Slider::new(&mut app.saved.font_scale, 0.8..=1.5).fixed_decimals(2)).changed() {
                    app.mark_dirty();
                }
            });
            if ui.checkbox(&mut app.saved.auto_refresh, tr(language, "自动刷新引擎快照", "Refresh engine snapshots automatically")).changed() {
                app.mark_dirty();
            }
            ui.horizontal_wrapped(|ui| {
                ui.label(tr(language, "表面", "Surface"));
                for (effect, label) in [(SurfaceEffect::Off, tr(language, "不透明", "Opaque")), (SurfaceEffect::Translucent, tr(language, "半透明", "Translucent"))] {
                    if widgets::selectable_tab(ui, label, app.saved.effect == effect, &palette).clicked() {
                        app.saved.effect = effect;
                        app.mark_dirty();
                    }
                }
            });
            widgets::caption(
                ui,
                tr(language, "当前渲染器不提供实时背景模糊；半透明只改变面板透明度，不伪称模糊。", "This renderer has no live backdrop blur. Translucency changes panel opacity only and is not presented as blur."),
                &palette,
            );
        });
        provider_settings(ui, app, compact);
        catalog_settings(ui, app);
        watchdog_settings(ui, app);
        worker_settings(ui, app);
        data_settings(ui, app);
        widgets::card(ui, &palette, |ui| {
            widgets::section_title(ui, "PotatoKing", VERSION, &palette);
            widgets::key_value(ui, tr(language, "界面", "Interface"), "Rust · egui", &palette);
            widgets::key_value(ui, tr(language, "引擎", "Engine"), "Rust · Tokio · Hyper", &palette);
            widgets::key_value(ui, tr(language, "数据", "Data"), &app.data_dir.to_string_lossy(), &palette);
            widgets::caption(ui, "AGPL-3.0", &palette);
        });
    });
}

fn provider_settings(ui: &mut egui::Ui, app: &mut App, _compact: bool) {
    let palette = app.palette;
    let language = app.saved.language;
    widgets::card(ui, &palette, |ui| {
        widgets::section_title(ui, tr(language, "模型", "Models"), tr(language, "服务商与密钥仅保存在本机", "Providers and keys are stored only on this device"), &palette);
        let providers = app.snapshot.providers.clone();
        for provider in providers {
            egui::Frame::none().fill(palette.card_high).rounding(9.0).inner_margin(egui::Margin::same(10.0)).show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(&provider.id).strong());
                    widgets::pill(ui, &provider.kind, palette.primary_container, palette.text);
                    ui.label(&provider.base_url);
                    ui.label(format!("{} models", provider.models.len()));
                });
                widgets::caption(ui, provider.models.join(", "), &palette);
            });
        }
        ui.separator();
        egui::Grid::new("provider-grid").num_columns(2).spacing(Vec2::new(10.0, 8.0)).show(ui, |ui| {
            ui.label(tr(language, "服务商 ID", "Provider id"));
            ui.add(TextEdit::singleline(&mut app.provider.id).desired_width(300.0));
            ui.end_row();
            ui.label(tr(language, "协议", "Protocol"));
            egui::ComboBox::from_id_salt("provider-kind")
                .selected_text(&app.provider.kind)
                .show_ui(ui, |ui| {
                    for kind in ["openai", "anthropic", "gemini", "ollama", "llama_cpp", "mnn", "custom"] {
                        ui.selectable_value(&mut app.provider.kind, kind.to_string(), kind);
                    }
                });
            ui.end_row();
            ui.label("Base URL");
            ui.add(TextEdit::singleline(&mut app.provider.base_url).desired_width(420.0));
            ui.end_row();
            ui.label("API Key");
            ui.add(TextEdit::singleline(&mut app.provider.api_key).password(true).desired_width(420.0));
            ui.end_row();
            ui.label(tr(language, "模型，逗号分隔", "Models, comma separated"));
            ui.add(TextEdit::singleline(&mut app.provider.models).desired_width(420.0));
            ui.end_row();
        });
        egui::CollapsingHeader::new(tr(language, "自定义请求头与请求体", "Custom headers and request body")).show(ui, |ui| {
            ui.label("Headers JSON");
            ui.add(TextEdit::multiline(&mut app.provider.headers).desired_rows(3).desired_width(f32::INFINITY).code_editor());
            ui.label("Body JSON");
            ui.add(TextEdit::multiline(&mut app.provider.body).desired_rows(3).desired_width(f32::INFINITY).code_editor());
        });
        ui.horizontal(|ui| {
            let can_register = !app.provider.id.trim().is_empty()
                && !app.provider.base_url.trim().is_empty()
                && !app.provider.model_list().is_empty();
            if ui.add_enabled(can_register && !app.provider_busy, egui::Button::new(tr(language, "注册", "Register")).fill(palette.primary)).clicked() {
                app.register();
            }
            if ui.add_enabled(!app.provider_busy, egui::Button::new(tr(language, "探测", "Probe"))).clicked() {
                app.probe();
            }
            if app.provider_busy {
                ui.spinner();
            }
        });
        if !app.provider_notice.is_empty() {
            widgets::caption(ui, &app.provider_notice, &palette);
        }
    });
}

fn catalog_settings(ui: &mut egui::Ui, app: &mut App) {
    let palette = app.palette;
    let language = app.saved.language;
    widgets::card(ui, &palette, |ui| {
        widgets::section_title(ui, tr(language, "模型目录", "Model catalog"), tr(language, "models.dev 能力与本机价目", "models.dev capabilities and local pricing"), &palette);
        ui.horizontal(|ui| {
            ui.add(TextEdit::singleline(&mut app.catalog_query).hint_text(tr(language, "搜索模型或服务商", "Search models or providers")).desired_width(280.0));
            if ui.checkbox(&mut app.catalog_reasoning, tr(language, "仅推理模型", "Reasoning only")).changed() {}
            if widgets::secondary_button(ui, tr(language, "搜索", "Search"), &palette).clicked() {
                app.search_catalog();
            }
            if app.catalog_busy {
                ui.spinner();
            }
        });
        let hits = app.catalog_hits.clone();
        ScrollArea::vertical().max_height(280.0).show(ui, |ui| {
            for hit in hits {
                ui.horizontal_wrapped(|ui| {
                    if ui.link(&hit.model.id).clicked() {
                        app.inspect_model(hit.provider.clone(), hit.model.id.clone());
                    }
                    widgets::pill(ui, &hit.provider_name, palette.card_high, palette.text);
                    if let Some(context) = hit.model.context {
                        ui.label(format!("{} ctx", format_count(context)));
                    }
                    if hit.model.reasoning.unwrap_or(false) {
                        widgets::pill(ui, "reasoning", palette.primary_container, palette.text);
                    }
                });
            }
        });
        if !app.capabilities.is_null() {
            code_block(ui, &pretty(&app.capabilities), &palette, 240.0);
        }
        if !app.catalog_status.is_null() {
            widgets::mono(ui, pretty(&app.catalog_status), &palette);
        }
    });
}

fn watchdog_settings(ui: &mut egui::Ui, app: &mut App) {
    let palette = app.palette;
    let language = app.saved.language;
    widgets::card(ui, &palette, |ui| {
        widgets::section_title(ui, tr(language, "看门狗", "Watchdog"), tr(language, "独立控制循环", "Independent control loop"), &palette);
        ui.horizontal_wrapped(|ui| {
            widgets::status_dot(ui, app.snapshot.watchdog.healthy, &palette);
            ui.label(if app.snapshot.watchdog.healthy { tr(language, "循环平稳", "Loop is quiet") } else { tr(language, "存在告警", "Alerts active") });
            ui.label(format_relative(app.snapshot.watchdog.last_heartbeat, now_ms()));
        });
        let alerts = app.snapshot.watchdog.alerts.clone();
        for alert in alerts {
            ui.colored_label(palette.warning, alert);
        }
        ui.horizontal(|ui| {
            ui.add(TextEdit::singleline(&mut app.watchdog_question).hint_text(tr(language, "为什么上一个执行体停止了？", "Why did the last worker stop?")).desired_width(f32::INFINITY));
            if ui.add_enabled(!app.watchdog_busy, egui::Button::new(tr(language, "提问", "Ask"))).clicked() {
                app.ask_watchdog();
            }
        });
        if app.watchdog_busy {
            ui.spinner();
        }
        if !app.watchdog_answer.is_empty() {
            ui.separator();
            ui.label(&app.watchdog_answer);
        }
    });
}

fn worker_settings(ui: &mut egui::Ui, app: &mut App) {
    let palette = app.palette;
    let language = app.saved.language;
    widgets::card(ui, &palette, |ui| {
        widgets::section_title(ui, tr(language, "执行体与任务", "Workers and tasks"), tr(language, "取消会停止执行体并记录事件", "Cancelling stops the worker and records an event"), &palette);
        let tasks = app.snapshot.tasks.clone();
        if tasks.is_empty() {
            widgets::caption(ui, tr(language, "尚未分派任务", "No tasks dispatched"), &palette);
        }
        for task in tasks {
            egui::Frame::none().fill(palette.card_high).rounding(9.0).inner_margin(egui::Margin::same(10.0)).outer_margin(egui::Margin::symmetric(0.0, 3.0)).show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(&task.title).strong());
                    widgets::pill(ui, &status(language, &task.status), palette.primary_container, palette.text);
                    widgets::mono(ui, short_id(&task.id, 16), &palette);
                    if task.status == "running" || task.status == "assigned" {
                        if widgets::danger_button(ui, tr(language, "取消", "Cancel"), &palette).clicked() {
                            let worker = task.assigned_worker.clone().unwrap_or_else(|| task.id.clone());
                            app.cancel(worker);
                        }
                    }
                });
                if let Some(result) = &task.result {
                    code_block(ui, &pretty(result), &palette, 180.0);
                }
            });
        }
    });
}

fn data_settings(ui: &mut egui::Ui, app: &mut App) {
    let palette = app.palette;
    let language = app.saved.language;
    widgets::card(ui, &palette, |ui| {
        widgets::section_title(ui, tr(language, "数据与诊断", "Data and diagnostics"), tr(language, "会话、记忆与账本维护", "Sessions, memory and ledger maintenance"), &palette);
        if !app.prices.is_null() {
            widgets::mono(ui, pretty(&app.prices), &palette);
        }
        ui.horizontal(|ui| {
            ui.label(tr(language, "保留天数", "Days to keep"));
            ui.add(TextEdit::singleline(&mut app.cleanup_days).desired_width(70.0));
            if widgets::danger_button(ui, tr(language, "清理旧用量", "Clean old usage"), &palette).clicked() {
                app.cleanup();
            }
            if widgets::secondary_button(ui, tr(language, "刷新目录状态", "Refresh catalog status"), &palette).clicked() {
                app.load_metadata();
            }
        });
        ui.separator();
        ui.label(tr(language, "读取 Worker Markdown 记忆", "Read Worker Markdown memory"));
        ui.horizontal(|ui| {
            ui.add(TextEdit::singleline(&mut app.memory_path).hint_text("/absolute/path/memory.md").desired_width(f32::INFINITY));
            if widgets::secondary_button(ui, tr(language, "读取", "Read"), &palette).clicked() {
                app.read_memory();
            }
        });
        if !app.memory_content.is_empty() {
            code_block(ui, &app.memory_content, &palette, 280.0);
        }
    });
}

fn code_block(ui: &mut egui::Ui, text: &str, palette: &crate::theme::Palette, height: f32) {
    egui::Frame::none()
        .fill(palette.card_high)
        .rounding(8.0)
        .inner_margin(egui::Margin::same(10.0))
        .show(ui, |ui| {
            ScrollArea::both().max_height(height).show(ui, |ui| {
                ui.add(
                    TextEdit::multiline(&mut text.to_string())
                        .font(TextStyle::Monospace)
                        .desired_width(f32::INFINITY)
                        .frame(false)
                        .interactive(false),
                );
            });
        });
}

fn pretty(value: &Value) -> String {
    serde_json::to_string_pretty(value).unwrap_or_else(|_| value.to_string())
}

fn flow_color(kind: &str, palette: &crate::theme::Palette) -> Color32 {
    match kind {
        "error" | "watchdog_alert" => palette.error,
        "tool_call" => palette.tertiary,
        "worker_done" => palette.success,
        "router_decision" => palette.secondary,
        "worker_start" => palette.primary,
        _ => palette.faint,
    }
}
