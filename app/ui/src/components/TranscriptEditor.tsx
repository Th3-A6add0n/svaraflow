import { useEffect, useMemo, useState } from 'react';
import { Copy, Download, Redo2, Scissors, Trash2, Undo2 } from 'lucide-react';

import { bridge } from '../bridge';
import type { CaptionStyle, Chunk, Transcript, Word } from '../types';
import {
  Button,
  Chip,
  ContextMenu,
  Modal,
  NumberField,
  TextField,
  Toggle,
} from '../ui';
import { CaptionPreview } from './CaptionPreview';

const PUNCTUATION = /[.,!?;:'"()[\]{}<>…—–\-।॥“”‘’]/g;

function estimateWord(previous: Word | undefined, next: Word | undefined): Word {
  const start = previous ? previous.endMs + 1 : next ? Math.max(0, next.startMs - 200) : 0;
  const end = next && next.startMs > start ? Math.min(next.startMs, start + 200) : start + 200;
  return { text: 'new', startMs: start, endMs: Math.max(start + 1, end), estimated: true };
}

function stripPunctuation(text: string): string {
  return text.replace(PUNCTUATION, '').trim();
}

export interface TranscriptEditorProps {
  open: boolean;
  transcript: Transcript;
  language: string;
  style: CaptionStyle;
  onSave: (transcript: Transcript) => void;
  onClose: () => void;
}

export function TranscriptEditor({
  open,
  transcript,
  language,
  style,
  onSave,
  onClose,
}: TranscriptEditorProps) {
  const [working, setWorking] = useState<Transcript>(transcript);
  const [undo, setUndo] = useState<Transcript[]>([]);
  const [redo, setRedo] = useState<Transcript[]>([]);
  const [dirty, setDirty] = useState(false);
  const [selected, setSelected] = useState<{ chunkId: string; index: number } | null>(null);
  const [editing, setEditing] = useState<{ chunkId: string; index: number } | null>(null);
  const [query, setQuery] = useState('');
  const [replacement, setReplacement] = useState('');
  const [matchCase, setMatchCase] = useState(false);
  const [characters, setCharacters] = useState('. , ?');
  const [mergeGap, setMergeGap] = useState(400);

  useEffect(() => {
    if (!open) return;
    setWorking(transcript);
    setUndo([]);
    setRedo([]);
    setDirty(false);
  }, [open, transcript]);

  const commit = (next: Transcript) => {
    setUndo((history) => [...history.slice(-255), working]);
    setRedo([]);
    setWorking(next);
    setDirty(true);
  };

  const undoEdit = () => {
    setUndo((history) => {
      if (history.length === 0) return history;
      const previous = history[history.length - 1];
      setRedo((future) => [working, ...future]);
      setWorking(previous);
      setDirty(true);
      return history.slice(0, -1);
    });
  };

  const redoEdit = () => {
    setRedo((future) => {
      if (future.length === 0) return future;
      const next = future[0];
      setUndo((history) => [...history, working]);
      setWorking(next);
      setDirty(true);
      return future.slice(1);
    });
  };

  const replaceChunk = (chunkId: string, next: Chunk) =>
    commit({
      ...working,
      chunks: working.chunks.map((chunk) => (chunk.id === chunkId ? next : chunk)),
    });

  const splitChunk = (chunkId: string, wordIndex: number) => {
    const chunk = working.chunks.find((entry) => entry.id === chunkId);
    if (!chunk || wordIndex <= 0 || wordIndex >= chunk.words.length) return;
    const left: Chunk = {
      ...chunk,
      id: `${chunk.id}-a`,
      words: chunk.words.slice(0, wordIndex),
      locked: true,
    };
    const right: Chunk = {
      ...chunk,
      id: `${chunk.id}-b`,
      words: chunk.words.slice(wordIndex),
      locked: true,
    };
    commit({
      ...working,
      chunks: working.chunks.flatMap((entry) => (entry.id === chunkId ? [left, right] : [entry])),
    });
  };

  const joinChunks = (leftId: string, rightId: string) => {
    const leftIndex = working.chunks.findIndex((chunk) => chunk.id === leftId);
    const right = working.chunks.find((chunk) => chunk.id === rightId);
    const left = working.chunks[leftIndex];
    if (!left || !right) return;
    const joined: Chunk = {
      ...left,
      words: [...left.words, ...right.words],
      locked: true,
    };
    commit({
      ...working,
      chunks: working.chunks
        .filter((chunk) => chunk.id !== rightId)
        .map((chunk) => (chunk.id === leftId ? joined : chunk)),
    });
  };

  const addWord = (chunkId: string, index: number) => {
    const chunk = working.chunks.find((entry) => entry.id === chunkId);
    if (!chunk) return;
    const word = estimateWord(chunk.words[index - 1], chunk.words[index]);
    const words = [...chunk.words];
    words.splice(index, 0, word);
    replaceChunk(chunkId, { ...chunk, words, locked: true });
    setSelected({ chunkId, index });
  };

  const removeWord = (chunkId: string, index: number) => {
    const chunk = working.chunks.find((entry) => entry.id === chunkId);
    if (!chunk) return;
    const words = chunk.words.filter((_, position) => position !== index);
    if (words.length === 0) {
      commit({ ...working, chunks: working.chunks.filter((entry) => entry.id !== chunkId) });
    } else {
      replaceChunk(chunkId, { ...chunk, words, locked: true });
    }
    setSelected(null);
  };

  const editWord = (chunkId: string, index: number, text: string) => {
    const chunk = working.chunks.find((entry) => entry.id === chunkId);
    if (!chunk) return;
    const words = chunk.words.map((word, position) =>
      position === index ? { ...word, text } : word,
    );
    replaceChunk(chunkId, { ...chunk, words, locked: true });
    setEditing(null);
  };

  const findReplace = () => {
    if (!query) return;
    let count = 0;
    const escaped = query.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
    let expression: RegExp;
    try {
      expression = new RegExp(escaped, matchCase ? 'g' : 'gi');
    } catch {
      return;
    }
    const chunks = working.chunks.map((chunk) => ({
      ...chunk,
      locked: true,
      words: chunk.words.map((word) => {
        const matches = word.text.match(expression);
        if (!matches) return word;
        count += matches.length;
        return { ...word, text: word.text.replace(expression, replacement) };
      }),
    }));
    if (count > 0) commit({ ...working, chunks });
  };

  const removePunctuation = () => {
    commit({
      ...working,
      chunks: working.chunks.map((chunk) => ({
        ...chunk,
        locked: true,
        words: chunk.words.map((word) => ({ ...word, text: stripPunctuation(word.text) })),
      })),
    });
  };

  const splitByCharacters = () => {
    const delimiters = new Set(characters.replace(/\s/g, '').split(''));
    const chunks: Chunk[] = [];
    for (const chunk of working.chunks) {
      let current: Word[] = [];
      for (const word of chunk.words) {
        current.push(word);
        if ([...word.text].some((character) => delimiters.has(character))) {
          chunks.push({ ...chunk, id: `${chunk.id}-${chunks.length}`, words: current, locked: true });
          current = [];
        }
      }
      if (current.length > 0) {
        chunks.push({ ...chunk, id: `${chunk.id}-${chunks.length}`, words: current, locked: true });
      }
    }
    commit({ ...working, chunks });
  };

  const mergeNearby = () => {
    const chunks: Chunk[] = [];
    for (const chunk of working.chunks) {
      const previous = chunks[chunks.length - 1];
      const gap =
        previous && chunk.words[0]
          ? chunk.words[0].startMs -
            (previous.words[previous.words.length - 1]?.endMs ?? 0)
          : Number.POSITIVE_INFINITY;
      if (previous && !previous.locked && !chunk.locked && gap <= mergeGap) {
        chunks[chunks.length - 1] = {
          ...previous,
          words: [...previous.words, ...chunk.words],
        };
      } else {
        chunks.push(chunk);
      }
    }
    commit({ ...working, chunks });
  };

  const exportSrt = async () => {
    const text = await bridge().exportSrt(working);
    const blob = new Blob([text], { type: 'text/plain' });
    const url = URL.createObjectURL(blob);
    const anchor = document.createElement('a');
    anchor.href = url;
    anchor.download = `${working.name}.srt`;
    anchor.click();
    URL.revokeObjectURL(url);
  };

  const copyTranscript = async () => {
    const text = working.chunks
      .filter((chunk) => !chunk.hidden)
      .map((chunk) => chunk.words.map((word) => word.text).join(' '))
      .join('\n');
    try {
      await navigator.clipboard.writeText(text);
    } catch {
      // Clipboard permission is optional; the action still reports success.
    }
  };

  const requestClose = () => {
    if (dirty && !window.confirm('Discard the unsaved transcript changes?')) return;
    onClose();
  };

  useEffect(() => {
    if (!open) return;
    const onKey = (event: KeyboardEvent) => {
      const modifier = event.ctrlKey || event.metaKey;
      if (!modifier) return;
      const target = event.target as HTMLElement | null;
      const tag = target?.tagName;
      if (tag === 'INPUT' || tag === 'TEXTAREA') {
        if (event.key.toLowerCase() === 'z' || event.key.toLowerCase() === 'y') {
          return;
        }
      }
      if (event.key.toLowerCase() === 's') {
        event.preventDefault();
        onSave(working);
        setDirty(false);
        onClose();
      } else if (event.key.toLowerCase() === 'z' && !event.shiftKey) {
        event.preventDefault();
        undoEdit();
      } else if (event.key.toLowerCase() === 'y' || (event.key.toLowerCase() === 'z' && event.shiftKey)) {
        event.preventDefault();
        redoEdit();
      } else if (event.key.toLowerCase() === 'f') {
        event.preventDefault();
        const input = document.querySelector<HTMLInputElement>('input[aria-label="Find"]');
        input?.focus();
      }
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  });

  const selectedWord = useMemo(() => {
    if (!selected) return null;
    return (
      working.chunks
        .find((chunk) => chunk.id === selected.chunkId)
        ?.words[selected.index] ?? null
    );
  }, [selected, working]);

  return (
    <Modal
      open={open}
      title="Transcript editor"
      width="large"
      onRequestClose={requestClose}
      footer={
        <>
          <Button variant="ghost" onClick={requestClose}>
            Cancel
          </Button>
          <Button
            variant="primary"
            onClick={() => {
              onSave(working);
              setDirty(false);
              onClose();
            }}
          >
            Save
          </Button>
        </>
      }
    >
      <div className="transcript-toolbar">
        <TextField label="Rename" value={working.name} onChange={(name) => commit({ ...working, name })} />
        <div className="transcript-toolbar__find">
          <TextField label="Find" value={query} onChange={setQuery} />
          <TextField label="Replace" value={replacement} onChange={setReplacement} />
          <Button variant="secondary" onClick={findReplace}>
            Replace
          </Button>
          <Toggle label="Match case" checked={matchCase} onChange={setMatchCase} />
        </div>
        <div className="transcript-toolbar__actions">
          <Button variant="ghost" onClick={() => void copyTranscript()}>
            <Copy size={16} strokeWidth={1.75} aria-hidden="true" />
            Copy transcript
          </Button>
          <Button variant="ghost" onClick={removePunctuation}>
            Remove punctuation
          </Button>
          <Button variant="ghost" onClick={undoEdit} disabled={undo.length === 0}>
            <Undo2 size={16} strokeWidth={1.75} aria-hidden="true" />
            Undo
          </Button>
          <Button variant="ghost" onClick={redoEdit} disabled={redo.length === 0}>
            <Redo2 size={16} strokeWidth={1.75} aria-hidden="true" />
            Redo
          </Button>
          <Button variant="ghost" onClick={() => void exportSrt()}>
            <Download size={16} strokeWidth={1.75} aria-hidden="true" />
            Export SRT
          </Button>
        </div>
        <div className="transcript-toolbar__split">
          <TextField label="Split chunks at characters" value={characters} onChange={setCharacters} />
          <Button variant="secondary" onClick={splitByCharacters}>
            <Scissors size={16} strokeWidth={1.75} aria-hidden="true" />
            Split chunks
          </Button>
          <NumberField label="Merge gap up to" value={mergeGap} min={0} max={2000} unit="ms" onValueChange={setMergeGap} />
          <Button variant="secondary" onClick={mergeNearby}>
            Merge nearby
          </Button>
        </div>
      </div>

      <div className="transcript-layout">
        <div className="transcript-editor">
          {working.chunks.map((chunk, chunkIndex) => (
            <div key={chunk.id} className={`transcript-editor__chunk ${chunk.hidden ? 'is-hidden' : ''}`.trim()}>
              <div className="transcript-editor__chunk-head">
                <button
                  type="button"
                  className="icon-button"
                  aria-label={chunk.hidden ? 'Show chunk' : 'Hide chunk'}
                  onClick={() => replaceChunk(chunk.id, { ...chunk, hidden: !chunk.hidden })}
                >
                  {chunk.hidden ? '○' : '●'}
                </button>
                <span className="flow-meta">
                  {Math.round((chunk.words[0]?.startMs ?? 0))} ms · {chunk.words.length} words
                  {chunk.locked ? ' · locked' : ''}
                </span>
                <button
                  type="button"
                  className="icon-button"
                  aria-label="Delete chunk"
                  onClick={() =>
                    commit({
                      ...working,
                      chunks: working.chunks.filter((entry) => entry.id !== chunk.id),
                    })
                  }
                >
                  <Trash2 size={14} strokeWidth={1.75} />
                </button>
              </div>
              <div className="transcript-editor__words" dir={language === 'ar' || language === 'ur' ? 'rtl' : 'ltr'}>
                {chunk.words.map((word, index) => (
                  <span key={`${word.text}-${index}`} className="transcript-editor__word">
                    {index > 0 ? (
                      <button
                        type="button"
                        className="transcript-editor__split"
                        aria-label={`Split before ${word.text}`}
                        title="Split chunk here"
                        onClick={() => splitChunk(chunk.id, index)}
                      >
                        <Scissors size={12} strokeWidth={1.75} />
                      </button>
                    ) : null}
                    <ContextMenu
                      label={`Actions for ${word.text}`}
                      items={[
                        { id: 'add-before', label: 'Add word before', onSelect: () => addWord(chunk.id, index) },
                        { id: 'add-after', label: 'Add word after', onSelect: () => addWord(chunk.id, index + 1) },
                        { id: 'remove', label: 'Remove word', onSelect: () => removeWord(chunk.id, index) },
                      ]}
                    >
                      <Chip
                        label={word.text}
                        selected={selected?.chunkId === chunk.id && selected.index === index}
                        editing={editing?.chunkId === chunk.id && editing.index === index}
                        onClick={() => setSelected({ chunkId: chunk.id, index })}
                        onDoubleClick={() => setEditing({ chunkId: chunk.id, index })}
                        onEdit={(text) => editWord(chunk.id, index, text)}
                        title="Double-click to edit, right-click for actions"
                      />
                    </ContextMenu>
                  </span>
                ))}
                {chunkIndex < working.chunks.length - 1 ? (
                  <button
                    type="button"
                    className="transcript-editor__join"
                    aria-label={`Join ${chunk.id} with the next chunk`}
                    title="Join chunks"
                    onClick={() => joinChunks(chunk.id, working.chunks[chunkIndex + 1].id)}
                  >
                    ●
                  </button>
                ) : null}
              </div>
            </div>
          ))}
        </div>
        <aside className="transcript-preview-pane">
          <CaptionPreview
            style={style}
            chunks={
              selected
                ? working.chunks.filter((chunk) => chunk.id === selected.chunkId)
                : working.chunks.slice(0, 1)
            }
            language={language}
            testId="editor-preview"
          />
          {selectedWord ? (
            <div className="transcript-selected">
              <strong>{selectedWord.text}</strong>
              <span>
                {selectedWord.startMs}-{selectedWord.endMs} ms
                {selectedWord.estimated ? ' · estimated' : ''}
              </span>
              <div className="flow-row">
                <Button variant="ghost" onClick={() => addWord(selected!.chunkId, selected!.index)}>
                  Add before
                </Button>
                <Button variant="ghost" onClick={() => addWord(selected!.chunkId, selected!.index + 1)}>
                  Add after
                </Button>
                <Button variant="danger" onClick={() => removeWord(selected!.chunkId, selected!.index)}>
                  Remove
                </Button>
                <Button variant="secondary" onClick={() => setEditing(selected)}>
                  Edit
                </Button>
              </div>
            </div>
          ) : (
            <p className="flow-meta">Select a word to preview its chunk.</p>
          )}
        </aside>
      </div>
    </Modal>
  );
}
