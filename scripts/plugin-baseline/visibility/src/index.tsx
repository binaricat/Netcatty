import { useEffect, useState } from 'react';
import { registerHostReactView, useViewVisible, useVisibleInterval } from '@netcatty/plugin-sdk/host-react';

function Clock() {
  const visible = useViewVisible();
  const [refresh, setRefresh] = useState(0);
  const [alarm, setAlarm] = useState(0);
  const [saved, setSaved] = useState(false);
  useVisibleInterval(() => setRefresh(n => n + 1), 100);
  useEffect(() => {
    const timer = setInterval(() => setAlarm(n => n + 1), 100);
    return () => clearInterval(timer);
  }, []);
  useEffect(() => {
    if (visible) return;
    const draft = setTimeout(() => setSaved(true), 200);
    return () => clearTimeout(draft);
  }, [visible]);
  return <div>{[Number(visible), refresh, alarm, Number(saved)].join('|')}</div>;
}
export default {
  activate(ctx) {
    for (const page of ['a', 'b']) {
      ctx.subscriptions.add(registerHostReactView(ctx.views, 'com.example.schedule.' + page, Clock));
    }
  },
};
