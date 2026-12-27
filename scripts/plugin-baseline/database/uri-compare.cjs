#!/usr/bin/env node
const assert = require('node:assert/strict');
const fs = require('node:fs');
const { join, resolve } = require('node:path');
const { spawnSync } = require('node:child_process');
const { createHash } = require('node:crypto');
const hash = bytes => createHash('sha256').update(bytes).digest('hex');

function frame(file, width, digest) {
  const bytes = fs.readFileSync(file);
  if (digest) assert.equal(hash(bytes),digest);
  const image = require('electron').nativeImage.createFromBuffer(bytes);
  assert.deepEqual(image.getSize(), { width: width * 2, height: 1520 });
  return { data:image.toBitmap(), stride:width * 8 };
}

// Content only. Distinguish a blank, a row of round masks and a row of
// literal characters. Do not write decoded characters or cropped passwords.
function paint(frame, rect, inset = 4) {
  const { data, stride } = frame;
  const left = Math.round((rect.x+inset)*2), top = Math.round((rect.y+inset)*2);
  const right = Math.round((rect.x+rect.width-inset)*2), bottom = Math.round((rect.y+rect.height-inset)*2);
  const sample = stride*top+4*left;
  const painted = [];
  const columns = new Set();
  let min = bottom, max = top;
  for (let y=top;y<bottom;y++) {
    for (let x=left;x<right;x++) {
      let contrast=0;
      for (let i=0;i<3;i++) contrast += Math.abs(data[y*stride+4*x+i]-data[sample+i]);
      if (contrast<200) continue;
      painted.push((y-top)*(right-left)+x-left);
      columns.add(x);
      min = Math.min(min,y); max = Math.max(max,y);
    }
  }
  let marks = 0;
  for (const x of columns) if (!columns.has(x-1)) marks++;
  return { count:painted.length, marks, height:painted.length?(max-min+1)/2:0,
    width:painted.length?(Math.max(...columns)-Math.min(...columns)+1)/2:0,
    footprint:hash(JSON.stringify(painted)) };
}

function validMask(ink, length) {
  if (!length) return !ink.count;
  return ink.marks === length && ink.height >= 2 && ink.height <= 7 &&
    ink.width >= length*3 && ink.width <= length*10;
}

function compare(reference,native) {
  const results=[];
  for (const locale of ['en','zh-CN']) {
    const dir=join(reference, locale, 'electron-database');
    const {records}=JSON.parse(fs.readFileSync(join(dir,'electron.json')));
    assert.equal(records.length,32);
    for (const theme of ['light','dark']) for (const width of [1100,760]) {
      const suffix = width+'-'+theme+(locale==='en'?'':'-zh-CN');
      let probes;
      for (const stage of ['03-invalid','04-parsed','05-wide','06-narrow','07-reselected','08-reopened']) {
        const name=theme+'-'+width+'-'+stage+'.png';
        const info=records.find(record=>record.name===name);
        assert.equal(info.locale,locale);
        const a=frame(join(dir,name),width,info.image);
        const b=frame(join(native,locale,'database-uri-'+stage.slice(3)+'-'+suffix+'.png'),width);
        const {error,fields,body,maskedLength,message}=info.form;
        const resultsAtStage={locale,theme,width,stage,fields:[],failures:[]};
        const fail = key => resultsAtStage.failures.push(key);
        if (stage==='03-invalid') {
          assert.equal(message,'Invalid connection URI format');
          const ref=paint(a,error,0), actual=paint(b,error,0);
          resultsAtStage.error={ref,actual};
          if (ref.count<100 || actual.count<ref.count*.6 || Math.abs(ref.width-actual.width)>6) fail('error');
        } else assert.equal(error,null);
        for (const [index,field] of fields.entries()) {
          if (field.y<body.y || field.y+field.height>body.y+body.height) continue;
          const ref=paint(a,field), actual=paint(b,field);
          if (field.type==='password') {
            const length=stage==='08-reopened'?0:6;
            assert.equal(maskedLength,length);
            assert.ok(validMask(ref,length),'unexpected Electron password mask at '+name);
            if (!validMask(actual,length)) fail('mask');
            resultsAtStage.password={ref,actual};
            if (stage==='05-wide') probes={ref,actual};
            if (stage==='06-narrow') {
              assert.equal(probes.ref.footprint,ref.footprint,'Electron mask changed');
              if (probes.actual.footprint!==actual.footprint) fail('value-dependent password pixels');
            }
          } else if (field.length) {
            if (ref.count<40 || actual.count<ref.count*.55 || actual.count>ref.count*1.85 ||
                Math.abs(ref.width-actual.width)>6) fail('field-'+index);
            resultsAtStage.fields.push({index,ref,actual});
          }
        }
        if (stage >= '05') assert.ok(resultsAtStage.password,'password field not fully visible');
        results.push(resultsAtStage);
      }
    }
  }
  fs.writeFileSync(join(native,'uri-comparison.json'),JSON.stringify(results,null,2));
  const failures=results.filter(r=>r.failures.length);
  console.log(results.length,'frames,',failures.length,'with mismatches.');
  if (failures.length) {
    for (const {locale,width,theme,stage,failures} of failures.slice(0,8))
      console.error(locale,width,theme,stage,failures);
    throw Error('Inspect uri-comparison.json');
  }
}
if (require.main === module || process.versions.electron) {
  const [reference, native] = process.argv.slice(2);
  assert(reference && native, 'Pass reference and native folders');
  if (process.versions.electron) {
    const { app } = require('electron');
    app.setPath('userData', process.env.NETCATTY_URI_PROFILE);
    app.dock?.hide();
    app.whenReady().then(() => compare(reference, native)).then(() => app.exit(0))
      .catch(e => { console.error(e); app.exit(1); });
  } else {
    const host = process.env.NETCATTY_HOST_ROOT || resolve(__dirname, '../../../../netcatty');
    const profile = fs.mkdtempSync(resolve(native, '.compare-'));
    try {
      const { ELECTRON_RUN_AS_NODE, ...env } = process.env;
      const electron = require(require.resolve('electron', { paths: [host] }));
      const result = spawnSync(electron, [__filename, resolve(reference), resolve(native), '--user-data-dir=' + profile],
        { stdio: 'inherit', timeout: 90000, env: { ...env, NETCATTY_URI_PROFILE: profile } });
      if (result.error) throw result.error;
      process.exitCode = result.status ?? 1;
    } finally { fs.rmSync(profile, { recursive: true, force: true }); }
  }
}
module.exports = { paint, validMask };
