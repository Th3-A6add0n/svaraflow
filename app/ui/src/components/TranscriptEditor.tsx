import { useEffect, useMemo, useRef, useState } from 'react';
import { Copy, Download, Lock, Redo2, Scissors, Trash2, Undo2, Unlock } from 'lucide-react';

import { bridge } from '../bridge';
import { describeError } from '../errors';
import type { CaptionStyle, EditorCommand, Transcript } from '../types';
import {
  Banner,
  Button,
  Chip,
  ContextMenu,
  Modal,
  NumberField,
  TextField,
  Toggle,
} from '../ui';
import { CaptionPreview } from './CaptionPreview';
import { COPY } from '../strings';

export interface TranscriptEditorProps {
  open: boolean;
  transcript: Transcript;
  language: string;
  style: CaptionStyle;
  onSave: (transcript: Transcript) => Promise<void>;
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
  const [name, setName] = useState(transcript.name);
  const [canUndo, setCanUndo] = useState(false);
  const [canRedo, setCanRedo] = useState(false);
  const [dirty, setDirty] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [note, setNote] = useState<string | null>(null);
  const [selected, setSelected] = useState<{ chunkId: string; index: number } | null>(null);
  const [editing, setEditing] = useState<{ chunkId: string; index: number } | null>(null);
  const [query, setQuery] = useState('');
  const [replacement, setReplacement] = useState('');
  const [matchCase, setMatchCase] = useState(false);
  const [characters, setCharacters] = useState('. , ?');
  const [mergeGap, setMergeGap] = useState(400);
  const [page, setPage] = useState(0);
  const PAGE_SIZE = 100;
  const pageCount = Math.max(1, Math.ceil(working.chunks.length / PAGE_SIZE));
  const pageChunks = working.chunks.slice(
    page * PAGE_SIZE,
    (page + 1) * PAGE_SIZE,
  );
  const session = useRef<string | null>(null);

  const closeSession = (sessionId: string) => {
    if (session.current === sessionId) session.current = null;
    try {
      void bridge()
        .editorClose(sessionId)
        .catch(() => undefined);
    } catch {
      // The bridge can disappear while a modal unmounts; closing is best effort.
    }
  };

  useEffect(() => {
    if (!open) return;
    let alive = true;
    setWorking(transcript);
    setName(transcript.name);
    setDirty(false);
    setError(null);
    setNote(null);
    setSelected(null);
    setEditing(null);
    void bridge()
      .editorOpen(transcript)
      .then((view) => {
        if (!alive) {
          closeSession(view.sessionId);
          return;
        }
        session.current = view.sessionId;
        setWorking(view.transcript);
        setCanUndo(view.canUndo);
        setCanRedo(view.canRedo);
      })
      .catch((openError) => {
        if (alive) setError(describeError(openError));
      });
    return () => {
      alive = false;
      if (session.current) closeSession(session.current);
    };
  }, [open, transcript]);

  const run = async (command: EditorCommand) => {
    if (!session.current || busy) return;
    setBusy(true);
    setError(null);
    try {
      const view = await bridge().editorApply(session.current, command);
      setWorking(view.transcript);
      setCanUndo(view.canUndo);
      setCanRedo(view.canRedo);
      setDirty(true);
      if (view.changed > 0) {
        setNote(`${view.changed} change${view.changed === 1 ? '' : 's'}`);
      }
    } catch (commandError) {
      setError(describeError(commandError));
    } finally {
      setBusy(false);
    }
  };

  const save = async () => {
    if (busy) return;
    setBusy(true);
    setError(null);
    try {
      let next = working;
      const trimmed = name.trim();
      if (session.current && trimmed && trimmed !== working.name) {
        const view = await bridge().editorApply(session.current, {
          kind: 'rename',
          name: trimmed,
        });
        next = view.transcript;
        setWorking(next);
        setCanUndo(view.canUndo);
        setCanRedo(view.canRedo);
      }
      await onSave(next);
      if (session.current) {
        await bridge().editorClose(session.current);
        session.current = null;
      }
      setDirty(false);
      onClose();
    } catch (saveError) {
      setError(`Save failed: ${describeError(saveError)}`);
    } finally {
      setBusy(false);
    }
  };

  const requestClose = () => {
    if (dirty && !window.confirm(COPY.transcriptEditor.discardTheUnsavedTranscriptChanges)) return;
    if (session.current) {
      void bridge().editorClose(session.current);
      session.current = null;
      setDirty(false);
    }
    onClose();
  };

  const exportSrt = async () => {
    const text = await bridge().exportSrt({ ...working, name });
    const blob = new Blob([text], { type: 'text/plain' });
    const url = URL.createObjectURL(blob);
    const anchor = document.createElement('a');
    anchor.href = url;
    anchor.download = `${name || working.name}.srt`;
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
        void save();
      } else if (event.key.toLowerCase() === 'z' && !event.shiftKey) {
        event.preventDefault();
        void run({ kind: 'undo' });
      } else if (
        event.key.toLowerCase() === 'y' ||
        (event.key.toLowerCase() === 'z' && event.shiftKey)
      ) {
        event.preventDefault();
        void run({ kind: 'redo' });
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

  const gapBefore = (chunkId: string, index: number): number => {
    const chunkIndex = working.chunks.findIndex((chunk) => chunk.id === chunkId);
    if (chunkIndex < 0) return 0;
    const chunk = working.chunks[chunkIndex];
    const word = chunk.words[index];
    if (!word) return 0;
    const previousEnd =
      index > 0
        ? chunk.words[index - 1].endMs
        : chunkIndex > 0
          ? (working.chunks[chunkIndex - 1].words.at(-1)?.endMs ?? 0)
          : 0;
    return word.startMs - previousEnd;
  };

  const canAddBeforeSelected = selected
    ? gapBefore(selected.chunkId, selected.index) > 0
    : false;

  return (
    <Modal
      open={open}
      title={COPY.transcriptEditor.transcriptEditor}
      width="large"
      onRequestClose={requestClose}
      footer={
        <>
          <Button variant="ghost" onClick={requestClose}>
            {COPY.transcriptEditor.cancel}</Button>
          <Button variant="primary" disabled={busy} onClick={() => void save()}>
            {COPY.transcriptEditor.save}</Button>
        </>
      }
    >
      {error ? (
        <Banner kind="error" title={COPY.transcriptEditor.theEditDidNotApply}>
          {error}
        </Banner>
      ) : null}
      <div className="transcript-toolbar">
        <TextField label={COPY.transcriptEditor.rename} value={name} onChange={(value) => {
          setName(value);
          setDirty(true);
        }} />
        <div className="transcript-toolbar__find">
          <TextField label={COPY.transcriptEditor.find} value={query} onChange={setQuery} />
          <TextField label={COPY.transcriptEditor.replace} value={replacement} onChange={setReplacement} />
          <Button
            variant="secondary"
            disabled={busy || !query}
            onClick={() =>
              void run({
                kind: 'findReplace',
                query,
                replacement,
                matchCase,
              })
            }
          >
            {COPY.transcriptEditor.replace}</Button>
          <Toggle label={COPY.transcriptEditor.matchCase} checked={matchCase} onChange={setMatchCase} />
        </div>
        <div className="transcript-toolbar__actions">
          <Button variant="ghost" onClick={() => void copyTranscript()}>
            <Copy size={16} strokeWidth={1.75} aria-hidden="true" />
            {COPY.transcriptEditor.copyTranscript}</Button>
          <Button variant="ghost" disabled={busy} onClick={() => void run({ kind: 'removePunctuation' })}>
            {COPY.transcriptEditor.removePunctuation}</Button>
          <Button variant="ghost" disabled={busy || !canUndo} onClick={() => void run({ kind: 'undo' })}>
            <Undo2 size={16} strokeWidth={1.75} aria-hidden="true" />
            {COPY.transcriptEditor.undo}</Button>
          <Button variant="ghost" disabled={busy || !canRedo} onClick={() => void run({ kind: 'redo' })}>
            <Redo2 size={16} strokeWidth={1.75} aria-hidden="true" />
            {COPY.transcriptEditor.redo}</Button>
          <Button variant="ghost" onClick={() => void exportSrt()}>
            <Download size={16} strokeWidth={1.75} aria-hidden="true" />
            {COPY.transcriptEditor.exportSRT}</Button>
        </div>
        <div className="transcript-toolbar__split">
          <TextField label={COPY.transcriptEditor.splitChunksAtCharacters} value={characters} onChange={setCharacters} />
          <Button
            variant="secondary"
            disabled={busy}
            onClick={() => void run({ kind: 'splitByCharacters', characters })}
          >
            <Scissors size={16} strokeWidth={1.75} aria-hidden="true" />
            {COPY.transcriptEditor.splitChunks}</Button>
          <NumberField label={COPY.transcriptEditor.mergeGapUpTo} value={mergeGap} min={0} max={2000} unit="ms" onValueChange={setMergeGap} />
          <Button
            variant="secondary"
            disabled={busy}
            onClick={() => void run({ kind: 'mergeNearby', gapMs: mergeGap })}
          >
            {COPY.transcriptEditor.mergeNearby}</Button>
        </div>
        {note ? <span className="flow-meta">{note}</span> : null}
      </div>

      {working.chunks.length > PAGE_SIZE ? (
        <div className="flow-row" aria-label={COPY.transcriptEditor.transcriptPages}>
          <Button
            variant="ghost"
            disabled={page === 0}
            onClick={() => setPage((current) => Math.max(0, current - 1))}
          >
            {COPY.transcriptEditor.previousPage}</Button>
          <span className="flow-meta">
            {COPY.transcriptEditor.chunks}{page * PAGE_SIZE + 1} {COPY.transcriptEditor.to}{' '}
            {Math.min(working.chunks.length, (page + 1) * PAGE_SIZE)} {COPY.transcriptEditor.of}{' '}
            {working.chunks.length}
          </span>
          <Button
            variant="ghost"
            disabled={page + 1 >= pageCount}
            onClick={() =>
              setPage((current) => Math.min(pageCount - 1, current + 1))
            }
          >
            {COPY.transcriptEditor.nextPage}</Button>
        </div>
      ) : null}

      <div className="transcript-layout">
        <div className="transcript-editor">
          {pageChunks.map((chunk, localIndex) => {
            const chunkIndex = page * PAGE_SIZE + localIndex;
            return (
            <div key={chunk.id} className={`transcript-editor__chunk ${chunk.hidden ? 'is-hidden' : ''}`.trim()}>
              <div className="transcript-editor__chunk-head">
                <button
                  type="button"
                  className="icon-button"
                  aria-label={chunk.hidden ? COPY.transcriptEditor.showChunk : COPY.transcriptEditor.hideChunk}
                  disabled={busy}
                  onClick={() => void run({ kind: 'setHidden', chunkId: chunk.id, hidden: !chunk.hidden })}
                >
                  {chunk.hidden ? '○' : '●'}
                </button>
                <button
                  type="button"
                  className="icon-button"
                  aria-label={chunk.locked ? COPY.transcriptEditor.unlockChunk : COPY.transcriptEditor.lockChunk}
                  disabled={busy}
                  onClick={() => void run({ kind: 'setLocked', chunkId: chunk.id, locked: !chunk.locked })}
                >
                  {chunk.locked ? (
                    <Unlock size={14} strokeWidth={1.75} />
                  ) : (
                    <Lock size={14} strokeWidth={1.75} />
                  )}
                </button>
                <span className="flow-meta">
                  {Math.round((chunk.words[0]?.startMs ?? 0))} {COPY.transcriptEditor.ms}{chunk.words.length} {COPY.transcriptEditor.words}{chunk.locked ? COPY.transcriptEditor.locked : ''}
                </span>
                <button
                  type="button"
                  className="icon-button"
                  aria-label={COPY.transcriptEditor.deleteChunk}
                  disabled={busy}
                  onClick={() => void run({ kind: 'deleteChunk', chunkId: chunk.id })}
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
                        title={COPY.transcriptEditor.splitChunkHere}
                        disabled={busy}
                        onClick={() => void run({ kind: 'split', chunkId: chunk.id, wordIndex: index })}
                      >
                        <Scissors size={12} strokeWidth={1.75} />
                      </button>
                    ) : null}
                    <ContextMenu
                      label={`Actions for ${word.text}`}
                      items={[
                        {
                          id: 'add-before',
                          label: COPY.transcriptEditor.addWordBefore,
                          disabled: busy || gapBefore(chunk.id, index) <= 0,
                          onSelect: () => {
                            setSelected({ chunkId: chunk.id, index });
                            void run({ kind: 'addWord', chunkId: chunk.id, index, text: 'new' });
                          },
                        },
                        {
                          id: 'add-after',
                          label: COPY.transcriptEditor.addWordAfter,
                          onSelect: () => {
                            setSelected({ chunkId: chunk.id, index: index + 1 });
                            void run({ kind: 'addWord', chunkId: chunk.id, index: index + 1, text: 'new' });
                          },
                        },
                        {
                          id: 'remove',
                          label: COPY.transcriptEditor.removeWord,
                          onSelect: () => {
                            setSelected(null);
                            void run({ kind: 'removeWord', chunkId: chunk.id, index });
                          },
                        },
                      ]}
                    >
                      <Chip
                        label={word.text}
                        selected={selected?.chunkId === chunk.id && selected.index === index}
                        editing={editing?.chunkId === chunk.id && editing.index === index}
                        onClick={() => setSelected({ chunkId: chunk.id, index })}
                        onDoubleClick={() => setEditing({ chunkId: chunk.id, index })}
                        onEdit={(text) => {
                          if (text !== word.text) {
                            void run({ kind: 'editWord', chunkId: chunk.id, index, text });
                          }
                          setEditing(null);
                        }}
                        onCancel={() => setEditing(null)}
                        title={COPY.transcriptEditor.doubleClickToEditRightClick}
                      />
                    </ContextMenu>
                  </span>
                ))}
                {chunkIndex < working.chunks.length - 1 ? (
                  <button
                    type="button"
                    className="transcript-editor__join"
                    aria-label={`Join ${chunk.id} with the next chunk`}
                    title={COPY.transcriptEditor.joinChunks}
                    disabled={busy}
                    onClick={() =>
                      void run({
                        kind: 'join',
                        leftId: chunk.id,
                        rightId: working.chunks[chunkIndex + 1].id,
                      })
                    }
                  >
                    ●
                  </button>
                ) : null}
              </div>
            </div>
          );
          })}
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
                {selectedWord.startMs}-{selectedWord.endMs} {COPY.transcriptEditor.ms2}{selectedWord.estimated ? COPY.transcriptEditor.estimated : ''}
              </span>
              <div className="flow-row">
                <Button
                  variant="ghost"
                  disabled={busy || !canAddBeforeSelected}
                  title={
                    canAddBeforeSelected
                      ? COPY.transcriptEditor.insertAWordBeforeThisOne
                      : COPY.transcriptEditor.thereIsNoTimingGapBefore
                  }
                  onClick={() => {
                    const target = selected!;
                    setSelected({ chunkId: target.chunkId, index: target.index });
                    void run({ kind: 'addWord', chunkId: target.chunkId, index: target.index, text: 'new' });
                  }}
                >
                  {COPY.transcriptEditor.addBefore}</Button>
                <Button
                  variant="ghost"
                  disabled={busy}
                  onClick={() => {
                    const target = selected!;
                    setSelected({ chunkId: target.chunkId, index: target.index + 1 });
                    void run({ kind: 'addWord', chunkId: target.chunkId, index: target.index + 1, text: 'new' });
                  }}
                >
                  {COPY.transcriptEditor.addAfter}</Button>
                <Button
                  variant="danger"
                  disabled={busy}
                  onClick={() => {
                    const target = selected!;
                    setSelected(null);
                    void run({ kind: 'removeWord', chunkId: target.chunkId, index: target.index });
                  }}
                >
                  {COPY.transcriptEditor.remove}</Button>
                <Button variant="secondary" disabled={busy} onClick={() => setEditing(selected)}>
                  {COPY.transcriptEditor.edit}</Button>
              </div>
            </div>
          ) : (
            <p className="flow-meta">{COPY.transcriptEditor.selectAWordToPreviewIts}</p>
          )}
        </aside>
      </div>
    </Modal>
  );
}
