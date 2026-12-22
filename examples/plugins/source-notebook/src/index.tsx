import React, { useRef, useState } from 'react';
import { definePlugin } from '@netcatty/plugin-sdk';
import { registerHostReactView } from '@netcatty/plugin-sdk/host-react';
import css from './style.css';

type Note = { id: number; text: string };
type Draft = { id: number | null; text: string };

// Keep even the full list within a single bounded view update.
const MAX_NOTES = 32;
const MAX_LENGTH = 80;

function Notebook() {
  const nextId = useRef(2);
  const [notes, setNotes] = useState<Note[]>([{ id: 1, text: 'Pack a sketchbook' }]);
  const [filter, setFilter] = useState('');
  const [draft, setDraft] = useState<Draft | null>(null);

  function save() {
    const text = draft?.text.trim();
    if (!draft || !text || text.length > MAX_LENGTH) return;
    if (draft.id === null) {
      if (notes.length >= MAX_NOTES) return;
      setNotes([{ id: nextId.current++, text }, ...notes]);
    } else {
      setNotes(notes.map((note) => (note.id === draft.id ? { ...note, text } : note)));
    }
    setFilter('');
    setDraft(null);
  }

  if (draft) {
    return (
      <section
        className="page"
        onKeyDown={(event) => {
          if (event.key === 'Escape') setDraft(null);
          if ((event.ctrlKey || event.metaKey) && event.key === 'Enter') save();
        }}
      >
        <h2>{draft.id === null ? 'New note' : 'Edit note'}</h2>
        <input
          placeholder="Note text"
          value={draft.text}
          onChange={(event) => setDraft({ ...draft, text: event.currentTarget.value })}
        />
        {draft.text.trim().length > MAX_LENGTH && <small>Shorten this note to 80 characters.</small>}
        <div className="row">
          <button
            type="button"
            disabled={!draft.text.trim() || draft.text.trim().length > MAX_LENGTH}
            onClick={save}
          >
            Save
          </button>
          <button type="button" onClick={() => setDraft(null)}>
            Cancel
          </button>
        </div>
      </section>
    );
  }

  const query = filter.trim().toLowerCase();
  const visible = notes.filter((note) => note.text.toLowerCase().includes(query));
  return (
    <section className="page">
      <div className="row">
        <h2>Pocket Notebook</h2>
        <button
          type="button"
          disabled={notes.length >= MAX_NOTES}
          onClick={() => setDraft({ id: null, text: '' })}
        >
          Add note
        </button>
      </div>
      <small>
        {notes.length >= MAX_NOTES
          ? 'Notebook full. Delete a note to make room.'
          : 'Notes are kept only while this page is open.'}
      </small>
      <input placeholder="Filter notes" value={filter} onChange={(event) => setFilter(event.target.value)} />
      <div className="notes">
        {!visible.length && <span>{notes.length ? 'No matching notes' : 'No notes yet'}</span>}
        {visible.map((note) => (
          <div key={note.id} className="row">
            <span>{note.text}</span>
            <button type="button" title={'Edit ' + note.text} onClick={() => setDraft(note)}>
              Edit
            </button>
            <button
              type="button"
              title={'Delete ' + note.text}
              onClick={() => setNotes(notes.filter((other) => other.id !== note.id))}
            >
              Delete
            </button>
          </div>
        ))}
      </div>
    </section>
  );
}

export default definePlugin({
  activate(context) {
    context.subscriptions.add(
      registerHostReactView(context.views, 'com.netcatty.source-notebook.vault', () => <Notebook />, css),
    );
  },
});
