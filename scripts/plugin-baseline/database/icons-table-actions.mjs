// Called only after testDanger creates and checks its own fresh sample table.
// Keep the SQL result markers in the original data-grid snapshots.
export async function tableActions(query,zh) {
  const table='netcatty_icons_probe';
  const rows=async (stage,n)=>{
    const from=stage.startsWith('exists')?"sqlite_master WHERE type='table' AND name='netcatty_icons_probe'":table;
    await query("SELECT '"+stage+":' || COUNT(*) AS probe FROM "+from);
    await settle(()=>find(node=>node.attributes?.['data-plugin-widget']==='data-grid'
      && node.attributes['data-plugin-widget-props'].includes(stage+':'+n)));
    await snapshot(stage);
  };
  const toggle=zh?'切换自动 / 手动事务模式':'Toggle Auto / Manual Transaction Mode';
  const mode=()=>fireEvent(find(node=>node.attributes?.title===toggle),{type:'click'});
  await mode();
  for(const [action,inside,after,n] of [
    [zh?'回滚':'Rollback','rollback','rolledback',0],
    [zh?'提交':'Commit','commit','committed',2],
  ]){
    await clickButton(zh?'开启事务':'Begin',true);
    await query('INSERT INTO netcatty_icons_probe VALUES (1), (2)');
    await rows(inside,2);
    await clickButton(action,true);
    await rows(after,n);
  }
  await mode();
  for(const [label,stage,kept,applied,left] of [
    [zh?'清空表数据':'Truncate Table','truncate','kept','emptied',2],
    [zh?'删除对象':'Drop Object','drop','existsKept','existsDropped',1],
  ]){
    for(const apply of [false,true]){
      const row=find(n=>n.element==='button'&&n.attributes?.title===table);
      const name=nodes(row).find(n=>n.element==='span'&&text(n)===table);
      await fireEvent(name,{type:'contextmenu',x:125,y:272});
      const item=()=>find(n=>n.attributes?.role==='menuitem'&&text(n).trim()===label);
      await settle(item);
      await fireEvent(item(),{type:'click'});
      const footer=()=>find(n=>n.attributes?.class==='ndb-drawer-footer');
      await settle(footer);
      const target=nodes(footer()).find(n=>n.element==='button'&&text(n).trim()===(apply?label:zh?'关闭':'Close'));
      const trigger=apply?nodes(target).find(n=>n.element==='img'):target;
      if(apply) assert.equal(trigger.attributes.src,'asset:assets/ui/check.svg');
      await snapshot(stage+(apply?'-confirm':'-close'));
      await fireEvent(trigger,{type:'click'});
      await settle(()=>!footer());
      await rows(apply?applied:kept,apply?0:left);
    }
  }
}
