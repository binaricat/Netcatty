// Use the original Database test host + its fresh, disposable sql.js sample.
// IDs emitted by the isolated Electron surface must match the replayed clicks.
import assert from 'node:assert/strict';
import { tableActions } from './icons-table-actions.mjs';
const tables=process.env.NETCATTY_DB_TABLE_ACTIONS==='1';
import { change, workbenchReference } from '../db/workbench-reference.mjs';

async function testDanger(additional) {
  const zh = context.environment.locale === 'zh-CN';
  const title = zh ? '高危 SQL 执行警告' : 'Destructive SQL Warning';
  const close = find(n=>n.element === 'button' && n.attributes?.['aria-label']===(zh?'关闭':'Close'));
  await fireEvent(close,{type:'click'});
  await settle(()=>findAll(isEngineTile).length===0);
  await clickButton('Launch Sample SQLite');
  await settle(()=>['customers','orders','products'].every(name=>text(tree).includes(name)));
  // Original connection notice lasts four seconds, floats over the controls
  // and passes clicks through. Let it expire before evaluating icon visibility.
  await act(async () => { await new Promise(resolve => setTimeout(resolve, 4100)); });
  await settle(() => !find(n => n.attributes?.class?.split(/\s+/).includes('ndb-toast')));
  const editor = find(n=>n.attributes?.['data-plugin-widget']==='code-editor');
  assert.ok(editor);
  const query = async value => {
    await fireEvent(editor, {type:'widget',widgetEvent:'change',detail:{value}});
    await clickButton(zh?'运行':'Run',true);
    await settle();
  };
  const check = async (label, count) => {
    await query("SELECT '"+label+":' || COUNT(*) AS probe FROM sqlite_master WHERE type='table' AND name='netcatty_icons_probe'");
    const marker = label+':'+count;
    await settle(()=>find(n=>n.attributes?.['data-plugin-widget']==='data-grid'
      && n.attributes['data-plugin-widget-props'].includes(marker)));
    assert(!text(tree).includes(title));
    await snapshot(label);
  };
  await query('CREATE TABLE netcatty_icons_probe (id INTEGER)');
  await check('created',1);
  if (additional) return additional(query,zh);
  for (const apply of [false,true]) {
    await query('DROP TABLE netcatty_icons_probe');
    await settle(()=>text(tree).includes(title));
    const button = buttonExact(apply ? (zh?'确认执行':'Execute Anyway') : (zh?'取消':'Cancel'));
    assert(button && !Object.hasOwn(button.attributes,'disabled'));
    const target = apply ? button.children.find(n=>n.element==='img') : button;
    if (apply) assert.equal(target.attributes.src,'asset:assets/ui/play.svg');
    await snapshot(apply?'danger':'cancel');
    await fireEvent(target,{type:'click'});
    await settle(()=>!text(tree).includes(title));
    await check(apply?'confirmed':'cancelled', apply?0:1);
  }
}

async function probe(wc, action, expected) {
  const read = () => wc.executeJavaScript('window.readButton('+JSON.stringify(action)+')');
  const before = await read();
  wc.debugger.attach('1.3');
  try {
    const mouse=(type)=>wc.debugger.sendCommand('Input.dispatchMouseEvent',{
      type,x:before.x,y:before.y,...(type==='mouseMoved'?{}:{button:'left',clickCount:1})});
    await mouse('mouseMoved');
    await new Promise(done=>setTimeout(done,120));
    const hover = await read();
    if (!hover.hovered || (before.filter && hover.filter!=='brightness(0) invert(1)'))
      throw Error('Hover did not activate: '+JSON.stringify(hover));
    const png=(await wc.capturePage()).toPNG({scaleFactor:2});
    await mouse('mousePressed');
    await mouse('mouseReleased');
    const {clicks}=await read();
    if (clicks.length!==1 || clicks[0]!==expected) throw Error('Click mismatch: '+JSON.stringify({expected,clicks}));
    await wc.debugger.sendCommand('Input.dispatchMouseEvent',{type:'mouseMoved',x:1,y:1});
    return {hover,before,clicks,png};
  } finally {
    wc.debugger.detach();
  }
}
function measure(action) {
  const root=window.fixtureContent;
  const button=root.querySelector('.ndb-drawer-footer '+
    (action==='cancel'?'.ndb-btn-secondary':action.endsWith('-close')?'.ndb-btn-ghost':'.ndb-btn-danger'));
  const icon=button.querySelector('img');
  const rect=(icon||button).getBoundingClientRect();
  return {x:Math.floor(rect.x+rect.width/2), y:Math.floor(rect.y+rect.height/2),
    hovered:button.matches(':hover'), filter:icon && getComputedStyle(icon).filter,
    clicks:window.iconEvents.filter(e=>e.type==='click').map(e=>e.nodeId)};
}

await workbenchReference({
  name:tables?'icons-table':'icons-danger',
  cases:tables?['01-welcome','02-connection-picker','created','rollback','rolledback','commit','committed',
    'truncate-close','kept','truncate-confirm','emptied','drop-close','existsKept','drop-confirm','existsDropped']:['01-welcome','02-connection-picker','created','cancel','cancelled','danger','confirmed'],
  clicks:tables?29:11,
  scope:'Sample SQLite create, cancel, confirm, read back',
  route(upstream) {
    const end=upstream.indexOf('  // Switch engines (SQLite');
    assert(end>0);
    return upstream.slice(0,end)+'  await ('+testDanger.toString()+')('+(tables?tableActions.toString():'')+');';
  },
  adaptRenderer(surface,capture) {
    surface=change(surface,'let content;', 'let content; window.iconEvents=[];');
    surface=change(surface,'onEvent={() => {}}','onEvent={event=>window.iconEvents.push(event)}');
    surface=change(surface,'const surface = document.querySelector',
      'window.fixtureContent=content; window.readButton='+measure.toString()+'; const surface = document.querySelector');
    capture=change(capture,'        records.push({ name, ...state, fixture: hash(raw), image: hash(png) });',`
        if (file==='danger.json'||file==='cancel.json'||file.endsWith('-confirm.json')||file.endsWith('-close.json')) {
          const action=file.slice(0,-5);
          const idx=meta.findIndex(step=>step.snapshot===action);
          const {png:active,...details}=await (${probe.toString()})(wc,action,meta[idx+1].event.nodeId);
          state.interaction=details;
          writeFileSync(join(output,name.replace('.png','-hover.png')),active);
        }
        records.push({ name, ...state, fixture: hash(raw), image: hash(png) });`);
    return {surface,capture};
  },
});
