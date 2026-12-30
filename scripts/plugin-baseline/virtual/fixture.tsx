import React, { useState } from 'react';
import { registerHostReactView, VirtualWindow, PluginDataGrid } from '@netcatty/plugin-sdk/host-react';

const columns = [
  { name: 'Ref', type: 'int', primaryKey: true, width: 100, nullable: false },
  { name: 'Title', type: 'text', width: 190 },
  { name: 'Loaned', type: 'bool', width: 100 },
  { name: 'Note', width: 190 },
  { name: 'Edition', width: 190 },
];
const books = Array.from({ length: 100 }, (_, i) => [i, 'Atlas ' + i, i % 2 === 0, null, 'Edition ' + i]);
function Catalogue() {
  const [dirtyCells, change] = useState({});
  const [log, report] = useState('');
  const [narrow, setNarrow] = useState(false);
  const [sort, order] = useState(null);
  const [selectedRowIndices, select] = useState([]);
  return <div style={{ position: 'absolute', left: 0, top: 540, width: narrow ? 370 : 576, height: 200 }}>
    <PluginDataGrid columns={columns} rows={books} editable dirtyCells={dirtyCells}
      selectedRowIndices={selectedRowIndices} onRowSelect={e => { select(e.selectedRowIndices); report('Selected rows ' + (e.selectedRowIndices.join(',') || 'none')); }}
      onCellSelect={e => report('Picked ' + e.value)} onCellCopy={e => report('Copied ' + e.text)}
      onCellContextMenu={e => report('Context ' + e.rowIndex + ' ' + e.colName)}
      sort={sort} onSortChange={e => {
        // Narrow the viewport for the first keyboard walk only. Loaned
        // starts just beyond its edge, then the title restores full size.
        setNarrow((e.column === 'Title' && !sort) || e.column === 'Loaned');
        order(e);
        report('Sort ' + e.column + ' ' + e.direction);
      }}
      onCellEdit={e => change(m => ({ ...m, [e.rowIndex + ':' + e.colName]: e.value }))} />
    <span style={{ position: 'absolute', left: 580, top: 0 }}>{log}</span>
  </div>;
}

function Shelf() {
  const [ready, setReady] = useState(false);
  const [selected, setSelected] = useState('');
  const [book, setBook] = useState(null);
  const [slot, setSlot] = useState(null);
  const [origin, setOrigin] = useState('');
  const jump = (set, row, column = 0) => set(last => ({ row, column, request: (last?.request ?? 0) + 1 }));
  if (!ready) return <button onClick={() => setReady(true)}>Schedule</button>;
  return (
    <section style={{ display: 'flex', flexDirection: 'column', width: '100%', height: '100%' }}>
      <VirtualWindow rowCount={100000} rowHeight={24} width={576} height={240}
        renderCell={r => 'Book ' + r} scrollTo={book}
        onKeyDown={e => { if (e.key === 'End') jump(setBook, 99999); }}
        onCellClick={r => setSelected('Selected book ' + r)} />
      <VirtualWindow rowCount={200} rowHeight={24} columnCount={1000} columnWidth={96}
        width={576} height={240} scrollTo={slot}
        renderCell={(r, c) => 'R' + r + ' C' + c}
        onWindowChange={({rows, columns}) => setOrigin('First ' + rows.first + ', ' + columns.first)}
        onKeyDown={e => { if (e.key === 'End') jump(setSlot, 199, 999); }}
        onCellClick={(r, c) => setSelected('Selected R' + r + ' C' + c)}
        onCellContextMenu={(r, c) => setSelected('Menu R' + r + ' C' + c)}
        onCellDoubleClick={(r, c) => setSelected('Open R' + r + ' C' + c)} />
      <span>Calendar ready</span>
      <span>{selected}</span>
      <span>{origin}</span>
      <Catalogue />
    </section>
  );
}
export default {
  activate(context) {
    context.subscriptions.add(registerHostReactView(context.views, 'com.netcatty.virtual-sample.vault', Shelf));
  },
};
