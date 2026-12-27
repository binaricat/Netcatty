// Copied to a disposable fixture project by graph-package.mjs for both hosts.
import React, { useEffect, useState } from 'react';
import { GraphResultCanvas } from './ui/components/GraphResultCanvas';
import { createUiTranslator } from './ui/i18n';

const nodes = ['A', 'B', 'C'].map(id => ({ id, labels: ['Person'], properties: { name: id } }));
const relationships = ['B', 'C'].map(id => ({
  id: 'A' + id, type: 'LINK', startNodeId: 'A', endNodeId: id, properties: {},
}));

export function GraphFixture({ environment, keyboard = false }) {
  // Observe only public callbacks. No test hook inside the authored canvas.
  const [trace, setTrace] = useState([]);
  const note = action => setTrace(previous => [...previous, action].slice(-16));
  const [locale, setLocale] = useState(environment.locale || 'en');
  const [theme, setTheme] = useState(environment.theme || 'dark');
  useEffect(() => {
    const sub = environment.onDidChange?.(ev => {
      setLocale(ev.locale || 'en');
      setTheme(ev.theme || 'dark');
    });
    return () => sub?.dispose();
  }, [environment]);
  return (
    <div className="ndb-workbench" data-theme={theme}>
      <GraphResultCanvas nodes={nodes} relationships={relationships} t={createUiTranslator(locale)}
        onSelectNode={keyboard ? id => note('s' + id) : undefined}
        onExpandNode={keyboard ? node => note('e' + node.id) : undefined}
      />
      {keyboard && trace.length > 1 && (
        <span className="ndb-mono graph-proof-events" style={{ position: 'absolute', bottom: 16, left: 12,
          whiteSpace: 'nowrap', fontSize: 11 }}>{trace.join(' ')}</span>
      )}
    </div>
  );
}
