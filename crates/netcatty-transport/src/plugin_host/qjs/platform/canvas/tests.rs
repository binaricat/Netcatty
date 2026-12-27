use super::*;
use rquickjs::{Context, Promise, Runtime};
use serde_json::json;

fn fonts() {
    register_canvas_fonts(
        include_bytes!("../../../../../../../app/assets/fonts/MonaSans-Regular.ttf"),
        include_bytes!("../../../../../../../app/assets/fonts/SarasaMonoSC-Regular.ttf"),
    );
}
fn worker() -> (Runtime, Context) {
    fonts();
    let rt = Runtime::new().unwrap();
    rt.set_memory_limit(64 << 20);
    let ctx = Context::full(&rt).unwrap();
    ctx.with(|c| install(&c, || false)).unwrap();
    (rt, ctx)
}

const DRAW: &str = r##"(async()=>{
  const canvas=new OffscreenCanvas(220,100),ctx=canvas.getContext("2d");
  if(ctx.drawImage || ctx.getImageData || canvas.getContext("webgl")) throw Error("readback");
  ctx.scale(2,2);
  ctx.fillStyle="#12345680";
  ctx.fillRect(0,0,10,10);
  ctx.fillStyle="#00ffff";
  ctx.beginPath(); ctx.arc(24,8,5,0,2*Math.PI); ctx.fill();
  ctx.strokeStyle="#ff0011";ctx.lineWidth=2;
  ctx.beginPath();ctx.moveTo(40,4);ctx.lineTo(54,4);ctx.stroke();
  ctx.fillStyle="#009944";
  ctx.beginPath();ctx.moveTo(70,0);ctx.lineTo(80,12);ctx.lineTo(60,12);ctx.fill();
  ctx.fillStyle="#000000";
  ctx.font="16px sans-serif";
  ctx.textAlign="center";ctx.fillText("中文",55,40);
  ctx.textAlign="right";ctx.fillText("A",110,40);
  const blob=await canvas.convertToBlob();
  canvas.width=0;
  return blob.arrayBuffer();
})()"##;

fn export(ctx: &Context) -> Vec<u8> {
    render(ctx, DRAW)
}

fn render(ctx: &Context, script: &str) -> Vec<u8> {
    ctx.with(|c| {
        let p: Promise = c.eval(script).unwrap();
        let buffer: ArrayBuffer = p
            .finish()
            .unwrap_or_else(|e| panic!("{e:?}: {:?}", c.catch()));
        // SAFETY: no calls into JS while the bytes are borrowed.
        unsafe { buffer.as_bytes().unwrap().to_vec() }
    })
}

#[test]
fn isolated_canvas_draws_scaled_shapes_and_distinct_cjk_characters() {
    let (_rt, ctx) = worker();
    let image = image::load_from_memory(&export(&ctx)).unwrap().to_rgba8();
    assert_eq!(image.dimensions(), (220, 100));
    assert_eq!(image.get_pixel(5, 5).0, [18, 52, 86, 128]);
    assert_eq!(image.get_pixel(48, 16).0, [0, 255, 255, 255]);
    assert_eq!(image.get_pixel(96, 8).0, [255, 0, 17, 255]);
    assert_eq!(image.get_pixel(140, 14).0, [0, 153, 68, 255]);
    assert_eq!(image.get_pixel(210, 8).0, [0; 4]);
    let glyph = |x| image::imageops::crop_imm(&image, x, 48, 32, 38).to_image();
    let first = glyph(78);
    let second = glyph(110);
    for area in [&first, &second, &glyph(188)] {
        assert!(area.pixels().filter(|p| p.0[3] > 128).count() > 70);
    }
    assert_ne!(first, second);
    if let Some(path) = std::env::var_os("NETCATTY_CANVAS_OUTPUT") {
        image.save(path).unwrap();
    }
}

#[test]
fn export_releases_buffers_and_commands_after_every_turn() {
    let (rt, ctx) = worker();
    let expected = export(&ctx);
    rt.run_gc();
    let start = rt.memory_usage();
    for _ in 0..100 {
        assert_eq!(export(&ctx), expected)
    }
    rt.run_gc();
    let end = rt.memory_usage();
    eprintln!(
        "100 exports: {} -> {} bytes, {} -> {} objects",
        start.memory_used_size, end.memory_used_size, start.obj_count, end.obj_count
    );
    assert!(end.memory_used_size <= start.memory_used_size + 2048);
    assert_eq!(start.obj_count, end.obj_count);
}

#[test]
fn native_rejects_hostile_queues_independent_of_js_checks() {
    fonts();
    assert_eq!(png(0, 128, b"[]").unwrap_err(), LIMIT);
    assert_eq!(png(4096, 4096, b"[]").unwrap_err(), LIMIT);
    assert_eq!(png(1, 1, &vec![b' '; 1536 * 1024 + 1]).unwrap_err(), LIMIT);
    for invalid in [
        json!({"op":"text","x":0,"y":0,"text":"x","size":12,"color":0,"align":"left","angle":181}),
        json!({"op":"image","url":"file:///private"}),
        json!({"op":"rect","x":0,"y":0,"w":1,"h":1,"color":0,"src":"res:"}),
        json!({"op":"circle","x":0,"y":0,"r":1000000,"color":0}),
        json!({"op":"path","points":[0,0,1,1,2],"color":0}),
        json!({"op":"path","points":vec![0;4098],"color":0}),
        json!({"op":"path","points":[0,0,1,2],"width":f32::MAX,"color":0}),
        json!({"op":"text","x":0,"y":0,"text":"x".repeat(1025),"size":12,"color":0,"align":"left"}),
        json!({"op":"text","x":0,"y":0,"text":"\u{10ffff}","size":12,"color":0,"align":"left"}),
    ] {
        assert!(png(1, 1, &serde_json::to_vec(&[invalid]).unwrap()).is_err());
    }
    let giant = json!({"op":"rect","x":0,"y":0,"w":4096,"h":4096,"color":0});
    assert_eq!(
        png(1, 1, &serde_json::to_vec(&vec![giant; 2]).unwrap()).unwrap_err(),
        LIMIT
    );
    let small = json!({"op":"rect","x":0,"y":0,"w":1,"h":1,"color":0});
    assert_eq!(
        png(1, 1, &serde_json::to_vec(&vec![small; 4097]).unwrap()).unwrap_err(),
        LIMIT
    );
}

#[test]
fn invalid_api_calls_do_not_break_worker_or_expose_sources() {
    let (_rt, ctx) = worker();
    ctx.with(|c| {
        let p: Promise = c
            .eval(
                r#" (async()=>{
            const canvas = new OffscreenCanvas(12,10), pen=canvas.getContext('2d');
            const rejects=[
                ()=>new OffscreenCanvas(123456,1),
                ()=>canvas.convertToBlob({type:'image/jpeg'}),
                ()=>pen.lineTo(NaN,0),
                ()=>pen.arc(0,1,-5,0,Math.PI*2),
                ()=>pen.scale(5,5),
                ()=>pen.fillText('x'.repeat(1025),0,0),
                ()=>{pen.fillStyle='url(file:///abc)';pen.fillRect(0,0,1,1)},
                ()=>new OffscreenCanvas(4096,4096).convertToBlob()
            ];
            for(const run of rejects) {
              try { await run() } catch { continue }
              return false
            }
            return true
        })()"#,
            )
            .unwrap();
        assert!(p.finish::<bool>().unwrap());
    });
    assert!(export(&ctx).starts_with(b"\x89PNG"));
}

#[test]
fn typical_2x_image_fits_a_worker_turn() {
    fonts();
    let start = Instant::now();
    let mut cmds = vec![json!({"op":"rect","x":0,"y":0,"w":2200,"h":720,"color":u32::MAX})];
    for i in 0..24 {
        cmds.push(json!({"op":"text","x":i*80,"y":670,"text":"中文A","size":22,"align":"left","color":255}));
        cmds.push(json!({"op":"path","points":[i*80,20,i*80,630,i*80+60,630,i*80+60,20],"color":0x009944ff}));
    }
    let bytes = png(2200, 720, &serde_json::to_vec(&cmds).unwrap()).unwrap();
    eprintln!("2200x720: {} bytes in {:?}", bytes.len(), start.elapsed());
    assert!(bytes.len() < 120 * 1024);
}

#[test]
fn worker_interrupt_also_applies_between_conversions() {
    let rt = Runtime::new().unwrap();
    let ctx = Context::full(&rt).unwrap();
    ctx.with(|c| {
        install(&c, || true).unwrap();
        let promise: Promise = c
            .eval("new OffscreenCanvas(10, 10).convertToBlob().catch(e=>e.message)")
            .unwrap();
        assert_eq!(
            promise.finish::<String>().unwrap(),
            "Canvas conversion interrupted"
        );
    });
}

/// NETCATTY_DRAWING_EXPORT points to the standalone SDK drawing-export.mjs.
/// Optional NETCATTY_DRAWING_SCENES is a JSON array of plain SDK scenes.
#[test]
#[ignore = "requires standalone SDK drawing-export.mjs"]
fn sdk_exports_png_in_worker() {
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    let path = std::env::var_os("NETCATTY_DRAWING_EXPORT").unwrap();
    let source = std::fs::read(path).unwrap();
    let scenes=std::env::var_os("NETCATTY_DRAWING_SCENES").map(|path|
        serde_json::from_slice::<Vec<serde_json::Value>>(&std::fs::read(path).unwrap()).unwrap()
    ).unwrap_or_else(||vec![json!({"width":150,"height":40,"commands":[{"kind":"stroke","colorRgba":255,"points":[1,1,140,1]}],"labels":[{"text":"Plane 中文","fontSize":14,"x":8,"y":5,"colorRgba":255}]})]);
    assert!(!scenes.is_empty());
    let (_rt, ctx) = worker();
    ctx.with(|c| {
        crate::plugin_host::qjs::codecs::install(&c).unwrap();
        let module = rquickjs::Module::declare(c.clone(), "drawing-export.mjs", source).unwrap();
        let (module, loaded) = module.eval().unwrap();
        loaded.finish::<()>().unwrap();
        let export: Function = module.get("drawingPng").unwrap();
        for (index, scene) in scenes.iter().enumerate() {
            let input = c.json_parse(scene.to_string()).unwrap();
            let p: Promise = export.call((input,)).unwrap();
            let url = p
                .finish::<String>()
                .unwrap_or_else(|e| panic!("scene {index}: {e:?}: {:?}", c.catch()));
            assert!(url.len() <= 160 * 1024);
            let data = STANDARD
                .decode(url.strip_prefix("data:image/png;base64,").unwrap())
                .unwrap();
            let image = image::load_from_memory(&data).unwrap().to_rgba8();
            assert_eq!(
                image.width(),
                (scene["width"].as_f64().unwrap() * 2.).round() as u32
            );
            assert_eq!(
                image.height(),
                (scene["height"].as_f64().unwrap() * 2.).round() as u32
            );
            assert!(image.pixels().any(|v| v.0 != [255; 4]));
            eprintln!(
                "scene {index} {:?} {} bytes",
                image.dimensions(),
                data.len()
            );
            if let Some(dir) = std::env::var_os("NETCATTY_DRAWING_OUTPUT") {
                std::fs::write(
                    std::path::PathBuf::from(dir).join(format!("scene-{index}.png")),
                    data,
                )
                .unwrap();
            }
        }
    })
}

#[test]
fn rotated_text_keeps_its_anchor_and_turns_in_both_directions() {
    fonts();
    for angle in [-90_i32, 90] {
        let queue = json!([{"op":"text","text":"ABC","x":50,"y":50,"angle":angle,"size":14,"align":"left","color":255}]);
        let img =
            image::load_from_memory(&png(100, 100, &serde_json::to_vec(&queue).unwrap()).unwrap())
                .unwrap()
                .to_rgba8();
        let mut far = 0;
        for (x, y, p) in img.enumerate_pixels() {
            if p.0[3] == 0 {
                continue;
            }
            assert!(x.abs_diff(50) < 16);
            let dy = (y as i32 - 50) * angle.signum();
            assert!(dy >= -1);
            far = far.max(dy);
        }
        assert!(far > 20);
    }
}

const PATTERNS: &str = r##"(async()=>{
  const c = new OffscreenCanvas(64,64), p = c.getContext("2d");
  p.scale(2,2);
  const g = p.createLinearGradient(0,10,0,22);
  g.addColorStop(1,'#0000ff80'); g.addColorStop(0,'#ff0000ff');
  p.fillStyle = g;
  p.beginPath(); p.moveTo(4,6); p.lineTo(22,6); p.lineTo(22,26); p.lineTo(4,26); p.fill();
  p.strokeStyle='#00ff00'; p.lineWidth=1;
  const d = [2,3]; p.setLineDash(d); d[0] = 20;
  p.beginPath(); p.moveTo(0,2); p.lineTo(32,2); p.stroke();
  p.beginPath(); p.moveTo(28,32); p.lineTo(28,0); p.stroke();
  p.setLineDash([]);
  p.beginPath(); p.moveTo(0,30); p.lineTo(24,30); p.stroke();
  return (await c.convertToBlob()).arrayBuffer();
})()"##;

#[test]
fn gradients_and_dashes_scale_clip_and_reset() {
    let (rt, ctx) = worker();
    let png = render(&ctx, PATTERNS);
    let pixels = image::load_from_memory(&png).unwrap().to_rgba8();
    assert_eq!(pixels.get_pixel(2, 20).0, [0; 4]);
    assert_eq!(pixels.get_pixel(12, 16).0, [255, 0, 0, 255]);
    assert_eq!(pixels.get_pixel(12, 48).0, [0, 0, 255, 128]);
    let [red, green, blue, alpha] = pixels.get_pixel(12, 32).0;
    assert!(red > 90 && blue > 90 && green == 0 && (181..200).contains(&alpha));
    for i in 0..64 {
        let expected = if i % 10 < 4 { [0, 255, 0, 255] } else { [0; 4] };
        assert_eq!(pixels.get_pixel(i, 4).0, expected, "horizontal dash {i}");
        assert_eq!(
            pixels.get_pixel(56, 63 - i).0,
            expected,
            "vertical dash {i}"
        );
        if i < 48 {
            assert_eq!(pixels.get_pixel(i, 60).0, [0, 255, 0, 255]);
        }
    }
    rt.run_gc();
    let start = rt.memory_usage();
    for _ in 0..100 {
        assert_eq!(render(&ctx, PATTERNS), png);
    }
    rt.run_gc();
    let end = rt.memory_usage();
    eprintln!(
        "100 patterned exports: {} -> {} bytes, {} -> {} objects",
        start.memory_used_size, end.memory_used_size, start.obj_count, end.obj_count
    );
    assert_eq!(start.obj_count, end.obj_count);
    assert!(end.memory_used_size <= start.memory_used_size + 2048);
}

#[test]
fn worker_enforces_pattern_limits_before_export() {
    let (_rt, ctx) = worker();
    ctx.with(|c| {
        let valid: bool = c
            .eval(
                r##"(()=>{
          const c = new OffscreenCanvas(64,64), p = c.getContext('2d');
          const line = x => {p.beginPath();p.moveTo(0,0);p.lineTo(x,0);p.stroke()};
          const fails = f => {try {f();return false} catch {return true}};
          const g = p.createLinearGradient(0,0,0,10);
          g.addColorStop(0,'#000000');
          p.fillStyle=g; p.beginPath();p.moveTo(0,0);p.lineTo(0,1);p.lineTo(2,2);
          p.setLineDash([1,1]);
          const invalid = [
            ()=>p.createLinearGradient(0,0,1,1),()=>p.createLinearGradient(0,3,0,3),
            ()=>p.createLinearGradient(0,3,0,1),()=>p.createLinearGradient(0,0,0,Infinity),
            ()=>g.addColorStop(.5,'#000000'),()=>g.addColorStop(0,'#000000'),
            ()=>g.addColorStop(1,'bad'),()=>p.fill(),()=>p.stroke(),
            ()=>p.setLineDash([1]),()=>p.setLineDash([1,2,3]),()=>p.setLineDash([1,0]),
            ()=>p.setLineDash([NaN,2]),()=>p.setLineDash([1,1025]),
            ()=>line(4097)
          ];
          if (!invalid.every(fails)) return false;
          for(let i=0;i<8;i++) line(4096);
          if (!fails(()=>line(1))) return false;
          c.width=64;
          line(4097);
          p.setLineDash([1,1]); line(4096);
          return true;
        })()"##,
            )
            .unwrap();
        assert!(valid);
    });
}

#[test]
fn native_rechecks_pattern_commands_and_total_dash_limit() {
    let fill = json!({"op":"path","points":[0,0,10,0,10,10],"color":255});
    let line = json!({"op":"path","points":[0,1,4096,1],"color":255,"width":1,"dash":[1,1]});
    let render = |queue: Vec<serde_json::Value>| png(16, 16, &serde_json::to_vec(&queue).unwrap());
    assert!(render(vec![line.clone(); 8]).is_ok());
    assert_eq!(render(vec![line.clone(); 9]).unwrap_err(), LIMIT);
    for (field, value) in [
        ("points", json!([0, 0, 4097, 0])),
        ("points", json!([0, 0, 3000, 3000])),
        ("points", json!([0, 1, 1, 2, 2, 3])),
        ("dash", json!([0, 1])),
        ("dash", json!([1, 5000])),
        ("dash", json!([1])),
        ("dash", json!([1, 1, 1])),
        ("gradient", json!({"top":0,"bottom":10,"end":123})),
    ] {
        let mut bad = line.clone();
        bad[field] = value;
        assert!(render(vec![bad]).is_err());
    }
    for value in [
        json!({"top":1,"bottom":-1,"end":0}),
        json!({"top":0,"bottom":0,"end":0}),
        json!({"top":0,"bottom":16385,"end":0}),
        json!({"top":0,"bottom":10}),
        json!({"top":0,"bottom":10,"end":-1}),
        json!({"top":0,"bottom":10,"end":0,"stops":[]}),
    ] {
        let mut bad = fill.clone();
        bad["gradient"] = value;
        assert!(render(vec![bad]).is_err());
    }
    let mut bad = fill;
    bad["dash"] = json!([1, 1]);
    assert!(render(vec![bad]).is_err());
}
