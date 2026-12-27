#!/usr/bin/env node
// Non-secret probes only. Never accept a user-supplied URI or credential.
import assert from 'node:assert/strict';
import { change, workbenchReference } from '../db/workbench-reference.mjs';

async function scenario() {
  const zh = context.environment.locale === 'zh-CN';
  const neo = () => find(n => isEngineTile(n) && text(n).includes('Neo4j'));
  const field = value => find(n => n.element === 'input' && n.attributes.value === value);
  const header = label => find(n => n.element === 'button' && n.attributes?.['aria-label'] === label);
  const form = () => find(n => n.attributes?.class?.includes('ndb-form-body'));
  const invalid = () => find(n => n.attributes?.class?.includes('ndb-field-error'));
  const password = () => find(n => n.element === 'input' && n.attributes?.type === 'password');
  const uri = () => find(n => n.element === 'input' && n.attributes?.placeholder?.startsWith('postgres://'));
  const click = node => fireEvent(node, {type:'click'});
  const edit = async (control,value) => {
    await fireEvent(control(), {type:'input', value, selectionStart:value.length, selectionEnd:value.length});
    await settle(() => control().attributes.value === value);
  };
  const probe = 'neo4j://qa%20user:%57%57%57%57%57%57@db.invalid:8765/audit%20db?sslmode=require';
  for (let round=0; round<3; round++) {
    if (round !== 1) await clickButton(zh ? '图数据库与向量' : 'Graph & AI',true);
    await settle(neo);
    await click(neo());
    await settle(() => form() && field('7687'));
    assert.equal(uri().attributes.value,'');
    if (round===0) {
      await edit(uri,'neo4j://db.invalid:nope');
      await clickButton(zh?'解析':'Parse',true);
      await settle(invalid);
      assert.equal(text(invalid()),'Invalid connection URI format');
      assert.ok(field('7687'));
      assert.equal(password().attributes.value,'');
      await snapshot('03-invalid');
      await edit(uri,probe);
      await clickButton(zh?'解析':'Parse',true);
      await settle(() => !invalid() && field('8765'));
      for (const value of ['qa user','db.invalid','audit db']) assert.ok(field(value));
      assert.ok(find(n => n.element==='select' && n.attributes?.value==='require'));
      assert.equal(password().attributes.value,'WWWWWW');
      // The original source does not clear this ordinary text field.
      assert.equal(uri().attributes.type,'text');
      assert.equal(uri().attributes.value,probe);
      await edit(uri,'');
      await snapshot('04-parsed');
      await snapshot('05-wide');
      await edit(password,'iiiiii');
      await snapshot('06-narrow');
      await click(header(zh?'返回':'Back'));
      await settle(()=>neo() && !form());
    } else {
      assert.equal(password().attributes.value,round===1?'iiiiii':'');
      await snapshot(round===1?'07-reselected':'08-reopened');
      await click(header(zh?'关闭':'Close'));
      await settle(()=>!form() && !password());
      if (round===1) {
        await clickButton(zh?'新建连接':'New Connection');
        await settle(()=>findAll(isEngineTile).length===24);
      }
    }
  }
  assert.equal(secrets.size,0);
}

function measure(content) {
  const form=content.querySelector('.ndb-form-body');
  if(!form) return null;
  const box = node => {
    if (!node) return null;
    const {x,y,width,height}=node.getBoundingClientRect();
    return {x,y,width,height};
  };
  const fields=[...form.querySelectorAll('input:not([type=checkbox])')];
  const password=form.querySelector('input[type=password]');
  const error=form.querySelector('.ndb-field-error');
  return {
    fields: fields.map(el=>({...box(el), type:el.type, length:el.value.length})),
    maskedLength:password.value.length, error:box(error), message:error?.textContent,
    body:box(form), offset:form.scrollTop, max:form.scrollHeight-form.clientHeight,
  };
}

await workbenchReference({
  name:'uri', clicks:12, scope:'Invalid URI and unsaved masked draft, reserved host only',
  cases:['01-welcome','02-connection-picker','03-invalid','04-parsed','05-wide','06-narrow','07-reselected','08-reopened'],
  route(upstream) {
    const start=upstream.indexOf('  // Switch engines (SQLite');
    assert.ok(start>0);
    return upstream.slice(0,start)+'  await ('+scenario.toString()+')();';
  },
  adaptRenderer(surface,capture) {
    surface=change(surface,'  const rendered = [...content.children]',`
      const measure = ${measure.toString()};
      const form = measure(content);
      window.scrollUri = async () => {
        const body = content.querySelector('.ndb-form-body');
        body.scrollTop = body.scrollHeight;
        await delay(100);
        return measure(content);
      };
      const rendered = [...content.children]`);
    surface=change(surface,'    theme: preset.id,','    form, theme: preset.id,');
    capture=change(capture,'        const shot = await wc.capturePage();',`
        if (state.form) {
          assert.equal(state.form.fields.length,8);
          if (Number(file.slice(0,2))>=5) {
            state.form = await wc.executeJavaScript('window.scrollUri()');
            assert.ok(state.form.offset>0 && Math.abs(state.form.offset-state.form.max)<=1);
          }
        }
        const shot = await wc.capturePage();`);
    return {surface,capture};
  },
});
