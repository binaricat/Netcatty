use super::*;
use ironrdp_dvc::DvcProcessor;
use ironrdp_egfx::pdu::*;
use ironrdp_pdu::geometry::ExclusiveRectangle;

fn send(gfx: &mut GraphicsPipelineClient, cmd: GfxPdu) {
    let data = ironrdp_core::encode_vec(&cmd).unwrap();
    gfx.process(1, &ironrdp_graphics::zgfx::wrap_uncompressed(&data))
        .unwrap();
}

fn mapped_surface(width: u16, height: u16) -> (GraphicsPipelineClient, DecodedImage) {
    let mut gfx = pipeline();
    gfx.start(1).unwrap();
    send(
        &mut gfx,
        GfxPdu::CapabilitiesConfirm(CapabilitiesConfirmPdu::from_typed(
            &ironrdp_egfx::pdu::CapabilitySet::V8 {
                flags: CapabilitiesV8Flags::SMALL_CACHE,
            },
        )),
    );
    assert!(gfx.is_active());
    send(
        &mut gfx,
        GfxPdu::ResetGraphics(ResetGraphicsPdu {
            width: width.into(),
            height: height.into(),
            monitors: vec![],
        }),
    );
    send(
        &mut gfx,
        GfxPdu::CreateSurface(CreateSurfacePdu {
            surface_id: 1,
            width,
            height,
            pixel_format: ironrdp_egfx::pdu::PixelFormat::XRgb,
        }),
    );
    send(
        &mut gfx,
        GfxPdu::MapSurfaceToOutput(MapSurfaceToOutputPdu {
            surface_id: 1,
            output_origin_x: 0,
            output_origin_y: 0,
        }),
    );
    let mut image = desktop_image(DesktopSize {
        width: 16,
        height: 16,
    })
    .unwrap();
    let _ = ironrdp_session::composite_graphics_pipeline(&mut gfx, &mut image).unwrap();
    assert_eq!((image.width(), image.height()), (width, height));
    (gfx, image)
}

#[test]
#[ignore = "local EGFX throughput probe, no wall-clock assertion"]
fn full_hd_egfx_composition() {
    let (mut gfx, mut image) = mapped_surface(1920, 1080);
    let start = std::time::Instant::now();
    for frame_id in 1..=30 {
        send(
            &mut gfx,
            GfxPdu::StartFrame(StartFramePdu {
                timestamp: Timestamp {
                    hours: 0,
                    minutes: 0,
                    seconds: 0,
                    milliseconds: 0,
                },
                frame_id,
            }),
        );
        send(
            &mut gfx,
            GfxPdu::SolidFill(SolidFillPdu {
                surface_id: 1,
                fill_pixel: Color {
                    r: frame_id as u8,
                    g: 32,
                    b: 74,
                    xa: 255,
                },
                rectangles: vec![ExclusiveRectangle {
                    left: 0,
                    top: 0,
                    right: 1920,
                    bottom: 1080,
                }],
            }),
        );
        send(&mut gfx, GfxPdu::EndFrame(EndFramePdu { frame_id }));
        let out = ironrdp_session::composite_graphics_pipeline(&mut gfx, &mut image).unwrap();
        let frame = extract(&image, out.region.unwrap()).unwrap();
        assert_eq!(frame.pixels.len(), 1920 * 1080 * 4);
        assert_eq!(
            &frame.pixels[frame.pixels.len() - 4..],
            &[frame_id as u8, 32, 74, 255]
        );
    }
    eprintln!(
        "1080p EGFX fill, composite and extract: {:?}/frame",
        start.elapsed() / 30
    );
}

#[tokio::test]
async fn graphics_wire_waits_for_end_frame_and_preserves_sparse_changes() {
    let cfg = settings(&RdpConfig::default(), RDP_PROTO_HYBRID_NLA);
    assert!(cfg.support_dyn_vc_gfx_protocol);
    assert_eq!(cfg.performance_flags.bits(), 0x84);
    assert_eq!(
        settings(
            &RdpConfig {
                desktop_scale_factor: 200,
                ..Default::default()
            },
            RDP_PROTO_HYBRID_NLA
        )
        .desktop_scale_factor,
        200
    );
    let (mut gfx, mut image) = mapped_surface(128, 96);
    for frame_id in 1..=100 {
        send(
            &mut gfx,
            GfxPdu::StartFrame(StartFramePdu {
                timestamp: Timestamp {
                    hours: 0,
                    minutes: 0,
                    seconds: 0,
                    milliseconds: 0,
                },
                frame_id,
            }),
        );
        for (left, top) in [(0, 0), (126, 94)] {
            send(
                &mut gfx,
                GfxPdu::SolidFill(SolidFillPdu {
                    surface_id: 1,
                    fill_pixel: Color {
                        r: frame_id as u8,
                        g: 32,
                        b: 74,
                        xa: 255,
                    },
                    rectangles: vec![ExclusiveRectangle {
                        left,
                        top,
                        right: left + 2,
                        bottom: top + 2,
                    }],
                }),
            );
            assert!(gfx.drain_output().is_empty());
        }
        send(&mut gfx, GfxPdu::EndFrame(EndFramePdu { frame_id }));
        assert_eq!(gfx.total_frames_decoded(), frame_id);
        let output = ironrdp_session::composite_graphics_pipeline(&mut gfx, &mut image).unwrap();
        let (tx, rx) = async_channel::bounded(5);
        assert!(
            publish(
                &image,
                output.region.unwrap(),
                output.regions,
                true,
                &tx,
                &CancellationToken::new()
            )
            .await
        );
        assert!(matches!(
            rx.try_recv().unwrap(),
            RemoteDesktopEvent::FrameBegin
        ));
        // Mapping the surface invalidates the whole output on the first frame.
        for _ in 0..if frame_id == 1 { 1 } else { 2 } {
            let RemoteDesktopEvent::Frame(frame) = rx.try_recv().unwrap() else {
                panic!("missing patch")
            };
            if frame_id == 1 {
                assert_eq!(frame.pixels.len(), 128 * 96 * 4);
                assert_eq!(&frame.pixels[..4], &[1, 32, 74, 255]);
                assert_eq!(&frame.pixels[frame.pixels.len() - 4..], &[1, 32, 74, 255]);
            } else {
                assert_eq!(frame.pixels.len(), 16, "frame {frame_id}");
                assert_eq!(
                    frame.pixels.as_ref(),
                    [frame_id as u8, 32, 74, 255].repeat(4)
                );
            }
        }
        assert!(matches!(
            rx.try_recv().unwrap(),
            RemoteDesktopEvent::FrameEnd
        ));
        assert!(rx.is_empty());
    }
}

#[tokio::test]
async fn cancellation_stops_a_backed_up_frame() {
    let (tx, _rx) = async_channel::bounded(1);
    let image = desktop_image(DesktopSize {
        width: 16,
        height: 16,
    })
    .unwrap();
    let cancel = CancellationToken::new();
    let rect = Rect {
        left: 0,
        top: 0,
        right: 15,
        bottom: 15,
    };
    let future = publish(&image, rect, vec![], true, &tx, &cancel);
    tokio::pin!(future);
    assert!(tokio::time::timeout(Duration::from_millis(20), &mut future)
        .await
        .is_err());
    cancel.cancel();
    assert!(!tokio::time::timeout(Duration::from_secs(1), future)
        .await
        .unwrap());
}
