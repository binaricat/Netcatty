import React, { useEffect, useState } from 'react';
import { definePlugin, type PluginContext } from '@netcatty/plugin-sdk';
import {
  registerHostReactView, Popover, Button, Text, Card, Stack, Input, Select,
  Checkbox, Textarea, Image, Badge,
} from '@netcatty/plugin-sdk/semantic';

function Hello({ settings }: { settings: PluginContext['settings'] }) {
  const [name, setName] = useState(''); const [greeting, setGreeting] = useState('');
  const [enabled, setEnabled] = useState(true); const [color, setColor] = useState('blue'); const [note, setNote] = useState(''); const [menu, setMenu] = useState(false);
  const [settingsError, setSettingsError] = useState('');
  const [settingsReady, setSettingsReady] = useState(false);
  useEffect(() => {
    let disposed = false;
    const revisions = new Map<string, number>();
    const apply = async (key: string) => {
      const revision = (revisions.get(key) ?? 0) + 1;
      revisions.set(key, revision);
      try {
        const value = await settings.get(`com.netcatty.hello-react-host.${key}`);
        if (disposed || revisions.get(key) !== revision) return;
        if (key === 'name') setName(typeof value === 'string' ? value : '');
        if (key === 'enabled') setEnabled(value !== false);
        if (key === 'color') setColor(value === 'green' ? 'green' : 'blue');
        if (key === 'note') setNote(typeof value === 'string' ? value : '');
      } catch {
        if (!disposed) setSettingsError('无法读取插件设置，请检查该插件的设置读取权限。');
      }
    };
    const subscription = settings.onDidChange(({ settingId }) => {
      const key = settingId.slice('com.netcatty.hello-react-host.'.length);
      if (['name', 'enabled', 'color', 'note'].includes(key)) void apply(key);
    });
    void Promise.all(['name', 'enabled', 'color', 'note'].map(apply)).then(() => {
      if (!disposed) setSettingsReady(true);
    });
    return () => { disposed = true; subscription.dispose(); };
  }, [settings]);
  if (!settingsReady) return <Text tone="muted">正在读取插件设置…</Text>;
  return <Stack gap={12} layout={{ maxWidth: 760, p: 24 }}>
    <Stack direction="row" align="center" gap={8}>
      <Image src="asset:mark.svg" alt="Example mark" width={32} height={32} />
      <Badge tone={color === 'green' ? 'success' : 'primary'}>NETCATTY · HELLO</Badge>
    </Stack>
    <Text variant="h1">你好，世界！</Text>
    <Text tone="muted">一个融入 Netcatty 的小工作台。试试问候、便签和菜单。</Text>
    {settingsError && <Text tone="danger">{settingsError}</Text>}
    <Card padding={16} layout={{ surface: 'muted' }}>
      <Stack gap={8}>
        <Text weight="medium">你的称呼</Text>
        <Stack direction="row" gap={8} align="center">
          <Input type="text" value={name} onChange={setName} placeholder="输入称呼" layout={{ flex: 1 }} />
          <Button disabled={!enabled} onClick={() => setGreeting(`你好，${name || '朋友'}！`)}>打个招呼</Button>
        </Stack>
        {greeting && <Text tone={color === 'green' ? 'success' : 'primary'}>{greeting}</Text>}
      </Stack>
    </Card>
    <Card padding={16} layout={{ surface: 'muted' }}>
      <Stack gap={10}>
        <Stack direction="row" align="center" justify="between" gap={12} wrap>
          <Checkbox label="启用问候" checked={enabled} onChange={setEnabled} />
          <Stack direction="row" align="center" gap={6}>
            <Text>颜色</Text>
            <Select value={color} onChange={setColor} options={[{value:'blue', label:'蓝色'}, {value:'green', label:'绿色'}]} />
          </Stack>
        </Stack>
        <Text weight="medium">便签</Text>
        <Textarea value={note} onChange={setNote} placeholder="试试中文输入" />
        <Text tone="muted">{enabled ? '已启用' : '已停用'} · {color} · {note}</Text>
        <Stack direction="row" gap={8} wrap>
          <Button variant="secondary" onClick={() => { setName('朋友'); setEnabled(true); setColor('green'); setNote('你好，Netcatty'); }}>填入示例</Button>
          <Button variant="secondary" anchorId="menu-trigger" onClick={() => setMenu(value => !value)}>自定义菜单</Button>
        </Stack>
        <Popover anchor="menu-trigger" open={menu} onClose={() => setMenu(false)}>
          <Stack gap={8} layout={{ p: 16 }}>
            <Text variant="h2">插件自定义内容</Text>
            <Text tone="muted">选择一个操作，或按 Esc 返回。</Text>
            <Button onClick={() => { setGreeting('你好，来自菜单的问候！'); setMenu(false); }}>从菜单打招呼</Button>
          </Stack>
        </Popover>
      </Stack>
    </Card>
  </Stack>;
}
export default definePlugin({ activate(context) {
  for (const id of ['vault', 'sidebar', 'tab', 'aside', 'panel', 'modal']) {
    context.subscriptions.add(registerHostReactView(context.views, `com.netcatty.hello-react-host.${id}`, () => <Hello settings={context.settings} />));
  }
} });
