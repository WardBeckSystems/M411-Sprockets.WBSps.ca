/*! Copyright (c) 2016 Tony Kuzub, contributor and maintainer (i@like.audio). Licensed under the Apache License, Version 2.0 (http://www.apache.org/licenses/LICENSE-2.0). Ward-Beck Systems is a trademark (Ward-Beck.com - Ward-Beck.ca). */
/**
 * ADM, the Audio Definition Model (ITU-R BS.2076), of a recording, on a sheet over the page: what the file says, what an
 * operator declares of it (beds and objects), and the key that makes the ADM file
 * (WardBeckSystems/WBSps.ca-Site-building-tools#179, #196). The Tap does the work: /api/catalogue/adm.
 *
 * - Declared, never guessed: a field that is left empty is not sent.
 * - A recording keeps its bytes: MAKE ADM FILE writes a new file "<name> adm.wav" beside it.
 * - A file that has a model already is only shown.
 *
 * Why a separate file: it has its own state and its own requests. index.ts opens it, TRANSPORT.ts has its keys.
 */

import { tapBase } from '../../src/core/tap-base';
import { escapeMarkup } from '../../src/core/escape-markup';

/** The route of the Tap. */
const ROUTE = '/api/catalogue/adm';
/** The choice of the kind of a source that is not a bed. */
const OBJECT = 'object';
/** The dialogue choices of the model (table A1-36 of ITU-R BS.2076), as the Tap names them. */
const DIALOGUE_KINDS = [
  'not_dialogue', 'music', 'effects', 'music_and_effects', 'dialogue', 'storyline_dialogue', 'voiceover', 'spoken_subtitle',
  'audio_description', 'commentary', 'emergency', 'mixed', 'complete_main', 'mixed_part', 'hearing_impaired', 'complete_main_with_audio_description',
];

/** Where an object is: in degrees, or in a cube from -1 to 1. */
export type Position = { azimuth?: number; elevation?: number; distance?: number; right?: number; front?: number; up?: number };
/** One source as the Tap keeps it. */
export interface Source {
  name: string;
  audio: { bed?: { pack: string; tracks: number[] }; object?: { track: number; position: Position } };
  performer?: { name: string; identifier?: string; agreed?: boolean };
  role?: string;
  language?: string;
  dialogue?: string;
}
/** A declaration as the Tap keeps it. */
export interface Declaration { programme?: { name: string; language?: string }; sources: Source[]; track_formats?: boolean }

/** One source in the fields of the sheet: each value is the text of its field. */
export interface Row {
  name: string; kind: string; tracks: string; first: string; second: string; performer: string; agreed: boolean; role: string; language: string; dialogue: string;
  /** What the fields do not show, so that it is not lost: the identifier of the performer, a distance, a height. */
  kept: { identifier?: string; position: Position };
}

/** The answer of the Tap. */
interface Shown {
  path: string; revision: number | null;
  audio: { channel_count: number; sample_rate: number; bit_depth: number };
  model: { programmes: { name: string | null; language: string | null }[]; sources: { name: string | null; tracks: number[]; pack: string | null; layout: string | null; language: string | null; dialogue: string | null; tags: [string, string][] }[]; findings: string[] } | null;
  model_error: string | null;
  declaration: Declaration | null;
  undeclared_tracks: number[] | null;
  layouts: { pack: string; name: string; channels: number }[];
}

const isCartesian = (position: Position): boolean => position.right !== undefined || position.front !== undefined;

/** Gives the fields of a source. */
export function rowOf(source: Source): Row {
  const { bed, object } = source.audio;
  const position = object?.position ?? {};
  const [first, second] = isCartesian(position) ? [position.right, position.front] : [position.azimuth, position.elevation];
  return {
    name: source.name, kind: bed?.pack ?? OBJECT, tracks: (bed?.tracks ?? (object ? [object.track] : [])).join(', '),
    first: String(first ?? 0), second: String(second ?? 0),
    performer: source.performer?.name ?? '', agreed: !!source.performer?.agreed, role: source.role ?? '',
    language: source.language ?? '', dialogue: source.dialogue ?? '',
    kept: { identifier: source.performer?.identifier, position },
  };
}

/** Gives the source of the fields. A wrong number goes to the Tap as it is, which says what is wrong. */
export function sourceOf(row: Row): Source {
  const tracks = row.tracks.split(/[\s,]+/).filter(Boolean).map(Number);
  const { position, identifier } = row.kept;
  const placed: Position = isCartesian(position)
    ? { ...position, right: Number(row.first), front: Number(row.second) }
    : { ...position, azimuth: Number(row.first), elevation: Number(row.second) };
  const source: Source = {
    name: row.name.trim(),
    audio: row.kind === OBJECT ? { object: { track: tracks[0] ?? 0, position: placed } } : { bed: { pack: row.kind, tracks } },
  };
  if (row.performer.trim()) source.performer = { name: row.performer.trim(), ...(identifier ? { identifier } : {}), ...(row.agreed ? { agreed: true } : {}) };
  if (row.role.trim()) source.role = row.role.trim();
  if (row.language.trim()) source.language = row.language.trim();
  if (row.dialogue) source.dialogue = row.dialogue;
  return source;
}

/** The sheet of one recording. */
class Sheet {
  private shown: Shown | null = null;
  private rows: Row[] = [];
  private programme = { name: '', language: '' };
  private trackFormats = false;
  /** True: the fields differ from what the Tap keeps. */
  private changed = false;
  private message = '';
  private busy = false;
  private readonly back = document.createElement('div');

  constructor(private path: string) {
    this.back.className = 'lb-ask-back';
    this.back.addEventListener('click', (clickEvent) => this.click(clickEvent));
    this.back.addEventListener('input', (inputEvent) => this.input(inputEvent));
    this.back.addEventListener('keydown', (keyEvent) => { if (keyEvent.key === 'Escape') this.back.remove(); keyEvent.stopPropagation(); });
    document.body.appendChild(this.back);
    this.render();
    if (path) void this.open(path);
  }

  /** Sends one request to the Tap. Gives its answer, or shows why not. */
  private async ask<Answer>(address: string, body?: unknown): Promise<Answer | null> {
    this.busy = true;
    this.message = 'working …';
    this.render();
    try {
      const response = await fetch(`${tapBase()}${address}`, body === undefined ? { cache: 'no-store' } : { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify(body) });
      const answer = await response.json().catch(() => null);
      if (response.ok && answer) { this.message = ''; return answer as Answer; }
      this.message = answer?.error ?? (response.status === 404 ? 'this Tap has no ADM: it is older than this page' : `the Tap answered ${response.status}`);
    } catch {
      this.message = 'no TAP';
    } finally {
      this.busy = false;
      this.render();
    }
    return null;
  }

  /** Keeps an answer of the Tap and fills the fields from it. */
  private take(shown: Shown): void {
    const declaration = shown.declaration;
    this.shown = shown;
    this.path = shown.path;
    this.rows = (declaration?.sources ?? []).map(rowOf);
    this.programme = { name: declaration?.programme?.name ?? '', language: declaration?.programme?.language ?? '' };
    this.trackFormats = !!declaration?.track_formats;
    this.changed = false;
    this.render();
  }

  private async open(path: string): Promise<void> {
    this.shown = null;
    this.path = path;
    const shown = await this.ask<Shown>(`${ROUTE}?path=${encodeURIComponent(path)}`);
    if (shown) this.take(shown);
  }

  private declaration(): Declaration {
    const { name, language } = this.programme;
    return {
      ...(name.trim() ? { programme: { name: name.trim(), ...(language.trim() ? { language: language.trim() } : {}) } } : {}),
      sources: this.rows.map(sourceOf),
      ...(this.trackFormats ? { track_formats: true } : {}),
    };
  }

  private async save(): Promise<void> {
    const revision = this.shown?.revision;
    const shown = await this.ask<Shown>(ROUTE, { action: 'declare', path: this.path, declaration: this.declaration(), ...(revision === null || revision === undefined ? {} : { revision }) });
    if (shown) this.take(shown);
  }

  private async make(): Promise<void> {
    const answer = await this.ask<{ made: { path: string }; in_catalogue: boolean; not_in_catalogue: string | null }>(ROUTE, { action: 'make', path: this.path });
    if (!answer) return;
    await this.open(answer.made.path);
    this.message = `made ${answer.made.path}${answer.in_catalogue ? '' : ` (not in the catalogue: ${answer.not_in_catalogue})`}`;
    this.render();
  }

  private click(clickEvent: Event): void {
    const target = clickEvent.target as HTMLElement;
    const key = target.closest<HTMLElement>('[data-adm]')?.dataset.adm;
    if (target === this.back || key === 'close') { this.back.remove(); return; }
    if (!key || this.busy) return;
    if (key === 'open') void this.open(this.back.querySelector<HTMLInputElement>('[data-adm-path]')!.value.trim());
    else if (key === 'save') void this.save();
    else if (key === 'make') void this.make();
    else {
      if (key === 'add') this.rows.push(rowOf({ name: '', audio: { object: { track: this.rows.length + 1, position: { azimuth: 0, elevation: 0 } } } }));
      else this.rows.splice(Number(key.slice('remove '.length)), 1);
      this.changed = true;
      this.render();
    }
  }

  /** Keeps what is typed. It draws again only where the choice changes what is shown. */
  private input(inputEvent: Event): void {
    const field = inputEvent.target as HTMLInputElement;
    const name = field.dataset.admField;
    if (!name) return;
    const value = field.type === 'checkbox' ? field.checked : field.value;
    const row = field.closest<HTMLElement>('[data-adm-row]')?.dataset.admRow;
    if (row !== undefined) Object.assign(this.rows[Number(row)]!, { [name]: value });
    else if (name === 'track_formats') this.trackFormats = field.checked;
    else Object.assign(this.programme, { [name]: value });
    const wasChanged = this.changed;
    this.changed = true;
    if (name === 'kind') this.render();
    else if (!wasChanged) this.back.querySelector<HTMLButtonElement>('[data-adm="make"]')?.setAttribute('disabled', '');
  }

  /** Gives what the file itself says. */
  private fileHtml(shown: Shown): string {
    if (shown.model_error) return `<p class="lb-adm-error">The model in the file cannot be read: ${escapeMarkup(shown.model_error)}</p>`;
    if (!shown.model) return '';
    const programmes = shown.model.programmes.map((programme) => `${programme.name ?? '(no name)'}${programme.language ? ` [${programme.language}]` : ''}`).join(', ');
    const rows = shown.model.sources.map((source) => `<tr><td>${escapeMarkup(source.name ?? '')}</td><td>${escapeMarkup(source.tracks.join(', '))}</td><td>${escapeMarkup(source.layout?.replace(/_.*/, '') ?? source.pack ?? '')}</td><td>${escapeMarkup(source.language ?? '')}</td><td>${escapeMarkup(source.dialogue?.replace(/_/g, ' ') ?? '')}</td><td>${escapeMarkup(source.tags.map(([kind, text]) => `${kind}: ${text}`).join('; '))}</td></tr>`).join('');
    return `<b>IN THE FILE</b>${programmes ? `<p>Programme: ${escapeMarkup(programmes)}</p>` : ''}
      <table><tr><th>NAME</th><th>TRACKS</th><th>LAYOUT</th><th>LANGUAGE</th><th>DIALOGUE</th><th>TAGS</th></tr>${rows}</table>
      ${shown.model.findings.map((finding) => `<p class="lb-adm-error">${escapeMarkup(finding)}</p>`).join('')}
      <p>This file has its model: it is shown and not changed. To change it, edit the recording that it was made from and make a new file.</p>`;
  }

  /** Gives the fields of one source. */
  private rowHtml(row: Row, index: number, layouts: Shown['layouts']): string {
    const text = (name: keyof Row, label: string, size: number) => `<label>${label}<input type="text" data-adm-field="${name}" value="${escapeMarkup(row[name])}" size="${size}" spellcheck="false"></label>`;
    const option = (value: string, label: string, picked: string) => `<option value="${escapeMarkup(value)}"${value === picked ? ' selected' : ''}>${escapeMarkup(label)}</option>`;
    const [first, second] = isCartesian(row.kept.position) ? ['RIGHT', 'FRONT'] : ['AZIMUTH', 'ELEVATION'];
    return `<fieldset data-adm-row="${index}">
      ${text('name', 'NAME', 14)}
      <label>KIND<select data-adm-field="kind">${option(OBJECT, 'object', row.kind)}${layouts.map((layout) => option(layout.pack, `bed ${layout.name.replace(/_.*/, '')} (${layout.channels})`, row.kind)).join('')}</select></label>
      ${text('tracks', row.kind === OBJECT ? 'TRACK' : 'TRACKS', 8)}
      ${row.kind === OBJECT ? text('first', first!, 5) + text('second', second!, 5) : ''}
      ${text('performer', 'PERFORMER', 14)}
      <label title="The person agreed to be named in files. Without this the name stays in the catalogue.">AGREED<input type="checkbox" data-adm-field="agreed"${row.agreed ? ' checked' : ''}></label>
      ${text('role', 'ROLE', 8)}
      ${text('language', 'LANGUAGE', 4)}
      <label>DIALOGUE<select data-adm-field="dialogue">${option('', 'not said', row.dialogue)}${DIALOGUE_KINDS.map((kind) => option(kind, kind.replace(/_/g, ' '), row.dialogue)).join('')}</select></label>
      <button type="button" class="wbs-key" data-adm="remove ${index}" aria-label="Remove this source">REMOVE</button>
    </fieldset>`;
  }

  /** Gives the fields of the declaration with their keys. */
  private editorHtml(shown: Shown): string {
    if (shown.model || shown.model_error) return '';
    const canMake = shown.declaration && !this.changed && !this.busy;
    const undeclared = shown.undeclared_tracks?.length ? `<p>Not declared: tracks ${escapeMarkup(shown.undeclared_tracks.join(', '))}. They stay in the audio and are not in the model.</p>` : '';
    return `<b>DECLARED</b>
      <fieldset><label>PROGRAMME<input type="text" data-adm-field="name" value="${escapeMarkup(this.programme.name)}" size="24"></label>
      <label>LANGUAGE<input type="text" data-adm-field="language" value="${escapeMarkup(this.programme.language)}" size="4"></label>
      <label title="Name track formats, as before edition 2 of ITU-R BS.2076. Some older readers know nothing else.">FOR OLDER READERS<input type="checkbox" data-adm-field="track_formats"${this.trackFormats ? ' checked' : ''}></label></fieldset>
      ${this.rows.map((row, index) => this.rowHtml(row, index, shown.layouts)).join('')}
      ${undeclared}
      <div><button type="button" class="wbs-key" data-adm="add">ADD SOURCE</button>
      <button type="button" class="wbs-key" data-adm="save"${this.busy ? ' disabled' : ''}>SAVE</button>
      <button type="button" class="wbs-key active" data-adm="make"${canMake ? '' : ' disabled'} title="Writes a new file beside the recording. Save first.">MAKE ADM FILE</button></div>`;
  }

  private render(): void {
    const shown = this.shown;
    const audio = shown?.audio;
    this.back.innerHTML = `<div class="lb-ask lb-adm" role="dialog" aria-label="ADM: the Audio Definition Model of a recording">
      <b>ADM · AUDIO DEFINITION MODEL</b>
      <div><input type="text" data-adm-path spellcheck="false" aria-label="File on the computer of the Tap" value="${escapeMarkup(this.path)}" placeholder="the path of a WAVE file on the computer of the Tap"><button type="button" class="wbs-key" data-adm="open">OPEN</button></div>
      ${audio ? `<p>${escapeMarkup(audio.channel_count)} tracks · ${escapeMarkup(audio.sample_rate)} Hz · ${escapeMarkup(audio.bit_depth)} bit</p>` : ''}
      <p class="lb-adm-message" role="status">${escapeMarkup(this.message)}</p>
      ${shown ? this.fileHtml(shown) + this.editorHtml(shown) : ''}
      <div><button type="button" class="wbs-key" data-adm="close">CLOSE</button></div>
    </div>`;
  }
}

/** Opens the sheet for the file at `path` on the computer of the Tap ("": the path is typed on the sheet). */
export function openAudioDefinitionModel(path: string): void {
  new Sheet(path);
}
