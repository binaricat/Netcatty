import React, { useState } from 'react';
import { createRoot } from 'react-dom/client';
import { PluginDataGrid } from 'electron-grid';

const columns = Array.from({ length: 24 }, (_, i) => ({ name: 'c' + (i + 1) }));
const rows = Array.from({ length: 120 }, (_, r) => columns.map(({ name }) => name + '-' + (r + 1)));
window.selections = [];

function Grid() {
  const [selected, set] = useState([]);
  return <PluginDataGrid editable columns={columns} rows={rows} selectedRowIndices={selected}
    onWidgetEvent={(event, payload) => {
      if (event === 'rowSelect') {
        window.selections.push(payload.selectedRowIndices);
        set(payload.selectedRowIndices);
      }
    }} />;
}
createRoot(document.getElementById('root')).render(<Grid />);
