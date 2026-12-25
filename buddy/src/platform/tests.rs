use super::*;

fn frame(host: &mut Host, ctx: &Context, size: Vec2, events: Vec<Event>) {
    let output = ctx.run(
        RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size / ctx.zoom_factor())),
            events,
            ..Default::default()
        },
        |ctx| host.show(ctx),
    );
    assert!(!output.shapes.is_empty());
    assert!(
        !output.shapes.iter().any(|s| match &s.shape {
            eframe::egui::Shape::Text(text) => text.galley.job.text.contains("use of widget ID"),
            _ => false,
        }),
        "Egui reported a widget ID collision"
    );
}

fn click(host: &mut Host, ctx: &Context, size: Vec2, target: Rect) {
    assert!(
        ctx.content_rect().contains_rect(target),
        "{target:?} exceeds {:?}",
        ctx.content_rect()
    );
    let pos = target.center();
    frame(host, ctx, size, vec![Event::PointerMoved(pos)]);
    for pressed in [true, false] {
        frame(
            host,
            ctx,
            size,
            vec![Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            }],
        );
    }
    for _ in 0..3 {
        frame(host, ctx, size, vec![]);
    }
}

#[test]
fn switch_both_games_at_minimum_and_wide_sizes() {
    let tmp = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    let mut registry = Registry::default();
    let mut dota = crate::games::dota();
    dota.prepare = || Err("unexpected reinitialization".into());
    registry.register(dota);
    let raven = crate::games::ravenswatch();
    registry.register(Plugin {
        library: None,
        ..raven
    });
    let mut host = Host::new(&ctx, registry, 0, false);
    host.entries[1].plugin.library = crate::games::ravenswatch().library;
    host.devices = Some(crate::devices::Devices::fixture());
    host.entries[0].state = State::Ready(Box::new(dk2b::plugin::offline(
        &ctx,
        tmp.path().join("dota"),
    )));
    host.entries[1].state = State::Ready(Box::new(crate::raven::Raven::new(
        ravenswatch_buddy::plugin::from_library(tmp.path().join("rw")).open(&ctx),
        Default::default(),
    )));
    for code in ["en", "ru"] {
        dk2b::plugin::install_locale(&ctx, code);
        assert_eq!(dk2b::plugin::russian(&ctx), code == "ru");
        for size in [vec2(640., 480.), vec2(720., 412.), vec2(1400., 950.)] {
            for next in [1usize, 0] {
                for _ in 0..4 {
                    frame(&mut host, &ctx, size, vec![]);
                }
                let anchor = || ctx.data(|d| d.get_temp::<Rect>(Id::new("picker-rect")).unwrap());
                let start = anchor();
                let rect = |id| ctx.data(|d| d.get_temp::<Rect>(id).unwrap());
                let gear = rect(Id::new("gear-rect"));
                click(&mut host, &ctx, size, gear);
                assert_eq!(host.settings, Some(Page::General));
                assert_eq!(start, anchor());
                for page in [Page::Game(host.current), Page::General] {
                    click(
                        &mut host,
                        &ctx,
                        size,
                        rect(Id::new(("settings-page", page))),
                    );
                    assert_eq!(host.settings, Some(page));
                    for i in 0..if page == Page::General { 3 } else { 2 } {
                        let (content, rect) = ctx.data(|d| {
                            d.get_temp::<(Vec2, Rect)>(Id::new(("settings-extent", i)))
                                .unwrap()
                        });
                        assert!(
                            content.x <= rect.width() + 1.,
                            "{code} {size:?} {next} {page:?} {i} {content:?} / {:?}",
                            rect.size()
                        );
                        assert!(ctx.content_rect().contains_rect(rect));
                    }
                    if page == Page::General {
                        let (available, actual) = ctx.data(|d| {
                            d.get_temp::<(Rect, Rect)>(Id::new("general-fit-bounds"))
                                .unwrap()
                        });
                        assert!(
                            available.expand(1.).contains_rect(actual),
                            "General content exceeds modal: {available:?} / {actual:?}"
                        );
                        let prior = rect(Id::new(("binding", 0usize)));
                        let developer_before = host.general.developer_mode().unwrap_or(false);
                        assert!(host.general.set_developer_mode(!developer_before));
                        for _ in 0..4 {
                            frame(&mut host, &ctx, size, vec![]);
                        }
                        assert_eq!(
                            prior,
                            rect(Id::new(("binding", 0usize))),
                            "Developer mode moved unrelated controls"
                        );
                        assert!(host.general.set_developer_mode(developer_before));
                        for _ in 0..4 {
                            frame(&mut host, &ctx, size, vec![]);
                        }
                        assert_eq!(prior, rect(Id::new(("binding", 0usize))));
                        frame(
                            &mut host,
                            &ctx,
                            size,
                            vec![
                                Event::PointerMoved(available.center()),
                                Event::MouseWheel {
                                    unit: MouseWheelUnit::Point,
                                    delta: vec2(0., -500.),
                                    modifiers: Modifiers::NONE,
                                },
                            ],
                        );
                        frame(&mut host, &ctx, size, vec![]);
                        assert_eq!(
                            prior,
                            rect(Id::new(("binding", 0usize))),
                            "General scrolled"
                        );
                    }
                    assert_eq!(gear, rect(Id::new("gear-rect")));
                }
                click(&mut host, &ctx, size, rect(Id::new(("binding", 0usize))));
                assert!(host.keys.listening());
                frame(
                    &mut host,
                    &ctx,
                    size,
                    vec![Event::Key {
                        key: Key::Escape,
                        physical_key: None,
                        pressed: true,
                        repeat: false,
                        modifiers: Modifiers::NONE,
                    }],
                );
                assert!(!host.keys.listening());
                assert_eq!(host.settings, Some(Page::General));
                click(&mut host, &ctx, size, rect(Id::new("settings-close")));
                assert_eq!(host.settings, None);
                let device = rect(Id::new("devices-rect"));
                let friends = Rect::from_center_size(pos2(34., device.center().y), Vec2::splat(1.));
                click(&mut host, &ctx, size, friends);
                assert!(Popup::is_id_open(&ctx, Id::new("network_contacts_manager")));
                let summary = rect(Id::new("device-summary"));
                assert!(summary.width() <= 291.);
                click(&mut host, &ctx, size, summary);
                assert_eq!(host.settings, Some(Page::General));
                click(&mut host, &ctx, size, rect(Id::new("settings-close")));
                click(&mut host, &ctx, size, device);
                assert_eq!(host.settings, Some(Page::General));
                assert_eq!(device, rect(Id::new("devices-rect")));
                click(&mut host, &ctx, size, rect(Id::new("settings-close")));
                assert_eq!(host.settings, None);

                click(&mut host, &ctx, size, start);
                assert_eq!(start, anchor());
                let target = ctx.data(|d| d.get_temp::<Rect>(Id::new(("choice", next))).unwrap());
                click(&mut host, &ctx, size, target);
                assert_eq!(host.current, next);
                let expected_fill = if next == 0 {
                    Color32::from_rgb(20, 19, 20)
                } else {
                    Color32::from_rgb(19, 19, 25)
                };
                assert_eq!(ctx.style().visuals.panel_fill, expected_fill);
                for _ in 0..3 {
                    frame(&mut host, &ctx, size, vec![]);
                }
                let after = anchor();
                assert!(
                    (start.center() - after.center()).length() <= 2.,
                    "{code} {size:?}: picker jumped from {start:?} to {after:?}, viewport {:?}, zoom {}",
                    ctx.content_rect(),
                    ctx.zoom_factor()
                );
                let after_gear = rect(Id::new("gear-rect"));
                assert!(
                    (gear.center() - after_gear.center()).length() <= 2.,
                    "{code} {size:?}: gear jumped from {gear:?} to {after_gear:?}"
                );
                assert!(
                    host.entries
                        .iter()
                        .all(|e| matches!(e.state, State::Ready(_)))
                );
            }
        }
    }
}

#[test]
fn ravenswatch_host_does_not_require_or_start_dota_services() {
    for with_dota in [false, true] {
        let tmp = tempfile::tempdir().unwrap();
        let ctx = Context::default();
        let mut registry = Registry::default();
        if with_dota {
            let mut dota = crate::games::dota();
            dota.prepare = || panic!("Dota service started without explicit request");
            registry.register(dota);
        }
        let raven = crate::games::ravenswatch();
        registry.register(Plugin {
            library: None,
            prepare: || Err("test fixture".into()),
            ..raven
        });
        let index = usize::from(with_dota);
        let mut host = Host::new(&ctx, registry, index, !with_dota);
        assert_eq!(host.services, with_dota.then_some(0));
        host.devices = Some(crate::devices::Devices::fixture());
        host.entries[index].state = State::Ready(Box::new(crate::raven::Raven::new(
            ravenswatch_buddy::plugin::from_library(tmp.path().join("rw")).open(&ctx),
            Default::default(),
        )));
        for page in [None, Some(Page::General), Some(Page::Game(index))] {
            host.settings = page;
            for _ in 0..3 {
                frame(&mut host, &ctx, vec2(1280., 800.), vec![]);
            }
            if with_dota {
                assert!(matches!(host.entries[0].state, State::Idle));
            }
        }
    }
}

#[test]
fn shared_viewport_fits_gamescope_physical_pixels() {
    let screen = vec2(1280., 800.);
    for native in [1., 26. / 12.] {
        let ctx = Context::default();
        for pass in 0..3 {
            let mut input = RawInput::default();
            input
                .viewports
                .get_mut(&ViewportId::ROOT)
                .unwrap()
                .native_pixels_per_point = Some(native);
            let size = screen / (native * ctx.zoom_factor());
            input.screen_rect = Some(Rect::from_min_size(Pos2::ZERO, size));
            let _ = ctx.run(input, |ctx| {
                fit_desktop(ctx, true);
                if pass > 0 {
                    assert!((ctx.content_rect().size() - vec2(1200., 750.)).length() < 0.1);
                }
            });
        }
    }
}
