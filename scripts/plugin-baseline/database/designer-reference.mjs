// The original V1 worker executes the drawer's SQL against its fresh sql.js
// sample. The Electron renderer below receives the worker's actual snapshots.
import assert from 'node:assert/strict';
import { change, workbenchReference } from '../db/workbench-reference.mjs';

async function designer(refreshLocale) {
  const zh = context.environment.locale === 'zh-CN';
  const create = zh ? '新建数据表' : 'Create Table';
  const close = find(n=>n.element === 'button' && n.attributes?.['aria-label']===(zh?'关闭':'Close'));
  await fireEvent(close,{type:'click'});
  await settle(()=>findAll(isEngineTile).length===0);
  await clickButton('Launch Sample SQLite');
  await settle(()=>['customers','orders','products'].every(name=>text(tree).includes(name)));
  await act(async () => { await new Promise(resolve => setTimeout(resolve,4100)); });
  await settle(() => !find(n => n.attributes?.class?.split(/\s+/).includes('ndb-toast')));
  const query = find(n=>n.attributes?.['data-plugin-widget']==='code-editor');
  assert.ok(query);
  await fireEvent(buttonExact('main'),{type:'contextmenu',x:65,y:180});
  const item=()=>find(n=>n.attributes?.role==='menuitem'&&text(n).trim()===create);
  await settle(item);
  await fireEvent(item(),{type:'click'});
  const field=(old,placeholder)=>find(n=>n.element==='input' && (n.attributes?.value??'')===old &&
    (!placeholder||n.attributes?.placeholder===placeholder));
  const edit=async (old,value,placeholder)=>{
    // The original React development fixture can defer the updater until
    // currentTarget is null. Exercise its own live locale notifications to
    // settle a fresh render before the field edit. Direct mode preserves
    // the unassisted sequence as a separate negative control.
    if(refreshLocale && old !== 'new_table'){
      const original = context.environment.locale;
      for(const lang of [zh?'en':'zh-CN',original]) {
        await act(async()=>{context.environment.locale=lang;environmentListeners.forEach(fn=>fn(context.environment));await tick()});
        await settle();
      }
    }
    await fireEvent(field(old,placeholder),{type:'input',value});
    await settle(()=>field(value,placeholder));
  };
  const preview=()=>{
    const drawer=find(n=>n.attributes?.role==='dialog'&&n.attributes?.['aria-label']===create);
    if (!drawer) return '';
    const editor=nodes(drawer).find(n=>n.attributes?.['data-plugin-widget']==='code-editor');
    if (!editor) return '';
    const props=JSON.parse(editor.attributes['data-plugin-widget-props']);
    assert.equal(props.readOnly,true);
    return props.value;
  };
  await settle(()=>preview().includes('"new_table"'));
  await snapshot('design-initial');
  await edit('new_table','qa_designer');
  await edit('name','caption');
  await clickButton(zh?'新增列':'Add Column',true);
  await settle(()=>field('col_3'));
  await edit('col_3','memo');
  await settle(()=>preview().includes('"memo" TEXT'));
  await snapshot('design-columns');
  await clickButton(zh?'新增外键':'Add Foreign Key',true);
  await settle(()=>field('','ref_table'));
  await edit('','memo','col (e.g. user_id)');
  await edit('','customers','ref_table');
  await settle(()=>preview().includes('FOREIGN KEY ("memo") REFERENCES "customers" ("id")'));
  await snapshot('design-key');
  await clickButton(create,true);
  await settle(()=>!preview()&&find(n=>n.element==='button'&&n.attributes?.title==='qa_designer'));
  const value = `SELECT (SELECT group_concat(name || ':' || type || ':' || pk, '|') FROM (SELECT name, type, pk FROM pragma_table_info('qa_designer') ORDER BY cid)) AS columns, "from" || '->' || "table" || '.' || "to" AS relation FROM pragma_foreign_key_list('qa_designer')`;
  await fireEvent(query, {type:'widget',widgetEvent:'change',detail:{value}});
  await clickButton(zh?'运行':'Run',true);
  await settle(()=>find(n=>n.attributes?.['data-plugin-widget']==='data-grid' &&
    ['id:INTEGER:1|caption:TEXT:0|memo:TEXT:0','memo->customers.id'].every(m=>n.attributes['data-plugin-widget-props'].includes(m))));
  await snapshot('design-readback');
}

// CDP clicks use drawer-relative positions and must identify the same
// original host node as the worker-side action following its snapshot.
function measure() {
  const drawer=window.fixtureContent.querySelector('.ndb-drawer-picker');
  const buttons=[...drawer.querySelectorAll('.ndb-inline-row .ndb-btn, .ndb-drawer-footer .ndb-btn-primary')];
  return buttons.map(button=>{
    const r=button.getBoundingClientRect();
    const x=r.left+r.width/2, y=r.top+r.height/2;
    if (!button.contains(drawer.getRootNode().elementFromPoint(x,y))) throw Error('covered: '+button.textContent);
    return [x,y];
  });
}

async function press(wc, point, expected) {
  const [x,y]=point;
  wc.debugger.attach('1.3');
  try {
    for(const type of ['mouseMoved','mousePressed','mouseReleased']){
      await wc.debugger.sendCommand('Input.dispatchMouseEvent',{
        type,x,y,...(type==='mouseMoved'?{}:{button:'left',clickCount:1})});
    }
    const ids=await wc.executeJavaScript('window.drawerEvents.filter(e=>e.type==="click").map(e=>e.nodeId)');
    if (ids.length!==1 || ids[0]!==expected) throw Error('Mismatched host click '+JSON.stringify({ids,expected}));
    await wc.debugger.sendCommand('Input.dispatchMouseEvent',{type:'mouseMoved',x:1,y:1});
    return ids[0];
  } finally {
    wc.debugger.detach();
  }
}

await workbenchReference({
  name:'designer',
  cases:['01-welcome','02-connection-picker','design-initial','design-columns','design-key','design-readback'],
  clicks:8,scope:process.env.NETCATTY_DB_DIRECT_EDIT === '1' ?
    'Original SQLite designer, direct edit' : 'Original SQLite designer, locale refreshes before column edits',
  route(upstream) {
    const end=upstream.indexOf('  // Switch engines (SQLite');
    assert(end>0);
    return upstream.slice(0,end)+'  await ('+designer.toString()+')('+(process.env.NETCATTY_DB_DIRECT_EDIT !== '1')+');';
  },
  adaptRenderer(surface,capture) {
    surface=change(surface,'let content;', 'let content; window.drawerEvents=[];');
    surface=change(surface,'onEvent={() => {}}','onEvent={event=>window.drawerEvents.push(event)}');
    surface=change(surface,'const surface = document.querySelector',
      'window.fixtureContent=content; const surface = document.querySelector');
    capture=change(capture,'        records.push({ name, ...state, fixture: hash(raw), image: hash(png) });',`
        if (/^design-(initial|columns|key)\\.json$/.test(file)) {
          state.buttons=await wc.executeJavaScript('('+(${measure.toString()}).toString()+')()');
          if(state.buttons.length!==3) throw Error('Expected all three drawer controls');
          const stage=file.slice(0,-5);
          const idx=meta.findIndex(step=>step.snapshot===stage);
          const action=meta.slice(idx+1).find(step=>step.event?.type==='click');
          const button=['design-initial','design-columns','design-key'].indexOf(stage);
          state.clicked=await (${press.toString()})(wc,state.buttons[button],action.event.nodeId);
        }
        records.push({ name, ...state, fixture: hash(raw), image: hash(png) });`);
    return {surface,capture};
  },
});
