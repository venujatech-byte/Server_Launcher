//! Regression coverage for usage parsing and bounded build-cache cleanup.

use super::{
    backend::{cache_filter, count, prune_args, Usage},
    usage::share,
};

#[test]
fn cleanup_has_a_bounded_age_and_only_targets_build_cache() {
    assert_eq!(cache_filter(7).as_deref(), Some("until=168h"));
    assert!(cache_filter(0).is_none());
    assert!(cache_filter(366).is_none());
    assert_eq!(
        prune_args("until=168h"),
        [
            "prune",
            "--builder",
            "default",
            "--filter",
            "until=168h",
            "--force"
        ]
    );
}

#[test]
fn disk_usage_accepts_docker_counts_and_sizes() {
    assert_eq!(count(&serde_json::json!("4")), "4");
    assert_eq!(count(&serde_json::json!(0)), "0");
    let usage = |size, reclaimable| {
        serde_json::from_value::<Usage>(serde_json::json!({
            "Type": "Images", "TotalCount": "4", "Active": 0,
            "Size": size, "Reclaimable": reclaimable
        }))
        .unwrap()
    };
    let row = usage("90.11kB", "43.1MB (20%)");
    assert_eq!(row.size.value, Some(90_110));
    assert_eq!(row.reclaimable.value, Some(43_100_000));
    assert_eq!(row.reclaimable.raw, "43.1MB (20%)");
    assert_eq!(usage("unknown", "0B").size.value, None);
    assert_eq!(share(0, 0), 0.0);
    assert_eq!(share(1, 4), 0.25);
    assert_eq!(share(2, 1), 1.0);
}

#[test]
fn closing_disk_usage_discards_the_pending_report() {
    use super::{Maintenance, Read};
    let (send, receiver) = std::sync::mpsc::channel();
    let mut maintenance = Maintenance {
        open: true,
        pending: Some(Read::from_receiver(receiver)),
        ..Default::default()
    };
    maintenance.close();
    assert!(!maintenance.open);
    assert!(send.send(Err("fixture".into())).is_err());
}

/// Draw the production dialog with a report already available. No Docker
/// request is needed and the test never clicks the final cleanup confirmation.
#[test]
fn disk_summary_is_compact_and_maintenance_remains_reachable() {
    use crate::docker::{jobs::JobQueue, page, Engine, EngineTarget};
    use egui::{vec2, Event, Modifiers, MouseWheelUnit, PointerButton, Pos2, Rect, Shape};

    fn visible(output: &egui::FullOutput, label: &str) -> Option<Rect> {
        output.shapes.iter().find_map(|entry| match &entry.shape {
            Shape::Text(text) if text.galley.text() == label && text.opacity_factor > 0.01 => {
                let rect = text.galley.rect.translate(text.pos.to_vec2());
                entry.clip_rect.contains(rect.center()).then_some(rect)
            }
            _ => None,
        })
    }

    for (size, narrow) in [(vec2(793.0, 731.0), false), (vec2(325.0, 525.0), true)] {
        let engine = Engine::Local(EngineTarget::new("disk-layout-fixture").unwrap());
        let mut queue = JobQueue::default();
        let rows = [
            ("Images", "1.52GB", if narrow { "608MB (40%)" } else { "0B (0%)" }),
            ("Containers", "69.63kB", "0B (0%)"),
            ("Local Volumes", "89.14MB", if narrow { "50MB (56%)" } else { "0B (0%)" }),
            ("Build Cache", "0B", "0B (0%)"),
        ].map(|(kind, size, reclaimable)| {
            serde_json::from_value::<Usage>(serde_json::json!({
                "Type": kind, "TotalCount": "4", "Active": 1, "Size": size, "Reclaimable": reclaimable,
            })).unwrap()
        }).into_iter().collect();

        let ctx = egui::Context::default();
        crate::lucide::setup_lucide_font(&ctx);
        page::set_theme(&ctx, &crate::theme::ThemeMode::default().palette());
        let mut maintenance = super::Maintenance {
            open: true,
            target: Some(engine.job_target()),
            report: Some(Ok(super::backend::Report {
                rows,
                prune_support: Ok(()),
            })),
            ..Default::default()
        };
        let mut time = 0.0;
        let mut draw = |dialog: &mut super::Maintenance, events: Vec<Event>| {
            time += 0.1;
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
                    time: Some(time),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        dialog.render(ui, &engine, "Fixture · SSH", false, &mut queue);
                    });
                },
            )
        };
        let click =
            |draw: &mut dyn FnMut(&mut super::Maintenance, Vec<Event>) -> egui::FullOutput,
             dialog: &mut super::Maintenance,
             pos| {
                let event = |pressed| Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::NONE,
                };
                draw(dialog, vec![Event::PointerMoved(pos), event(true)]);
                draw(dialog, vec![event(false)]);
            };
        let scroll =
            |draw: &mut dyn FnMut(&mut super::Maintenance, Vec<Event>) -> egui::FullOutput,
             dialog: &mut super::Maintenance,
             pos| {
                let mut output = draw(
                    dialog,
                    vec![
                        Event::PointerMoved(pos),
                        Event::MouseWheel {
                            unit: MouseWheelUnit::Point,
                            delta: vec2(0.0, -440.0),
                            modifiers: Modifiers::NONE,
                        },
                    ],
                );
                for _ in 0..5 {
                    output = draw(dialog, vec![]);
                }
                output
            };

        draw(&mut maintenance, vec![]);
        draw(&mut maintenance, vec![]);
        let output = draw(&mut maintenance, vec![]);
        let used = visible(&output, "Used on this engine").expect("usage heading");
        let reclaim = visible(&output, "Can be reclaimed").expect("reclaimable heading");
        let legend = [
            "●  Images 1.52 GB",
            "●  Containers 69.63 kB",
            "●  Local Volumes 89.14 MB",
            "●  Build Cache 0 B",
        ]
        .iter()
        .map(|label| visible(&output, label).expect(label))
        .reduce(Rect::union)
        .unwrap();
        assert!(legend.bottom() - used.top() < if narrow { 195.0 } else { 120.0 });
        if narrow {
            assert!(reclaim.top() > used.bottom());
        } else {
            assert!((reclaim.top() - used.top()).abs() < 5.0);
        }
        assert!(visible(&output, "1.61 GB").is_some());
        assert!(visible(&output, "Type").is_some());
        assert!(visible(&output, "Close").is_some());
        let value = visible(&output, if narrow { "658 MB" } else { "0 B" }).unwrap();
        let percent = visible(&output, if narrow { "41%" } else { "0%" }).unwrap();
        assert!((value.center().y - percent.center().y).abs() < 8.0);
        let fill = page::theme_for(&ctx).warning.gamma_multiply(0.16);
        let pill = output
            .shapes
            .iter()
            .find_map(|entry| match &entry.shape {
                Shape::Rect(shape)
                    if shape.fill == fill && shape.rect.contains(percent.center()) =>
                {
                    Some(shape.rect)
                }
                _ => None,
            })
            .expect("percent badge");
        assert!(pill.height() < 35.0);

        let review_label = format!("{}  Review cleanup", crate::lucide::EYE);
        let review = if narrow {
            assert!(visible(&output, &review_label).is_none());
            let scrolled = scroll(&mut draw, &mut maintenance, legend.center());
            visible(&scrolled, &review_label).expect("review is reachable by scrolling")
        } else {
            visible(&output, &review_label).expect("review is directly visible")
        };
        click(&mut draw, &mut maintenance, review.center());
        assert_eq!(maintenance.confirm, Some(7));

        let mut reviewed = draw(&mut maintenance, vec![]);
        if narrow && visible(&reviewed, "Confirm cache cleanup").is_none() {
            reviewed = scroll(&mut draw, &mut maintenance, review.center());
        }
        assert!(visible(&reviewed, "Confirm cache cleanup").is_some());
        click(
            &mut draw,
            &mut maintenance,
            visible(&reviewed, "Back").unwrap().center(),
        );
        assert!(maintenance.confirm.is_none());
        let after_back = draw(&mut maintenance, vec![]);
        click(
            &mut draw,
            &mut maintenance,
            visible(&after_back, "Close").unwrap().center(),
        );
        assert!(!maintenance.open);
    }
}
