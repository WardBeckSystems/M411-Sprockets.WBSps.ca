/*! Copyright (c) 2016 Tony Kuzub, contributor and maintainer (i@like.audio). Licensed under the Apache License, Version 2.0 (http://www.apache.org/licenses/LICENSE-2.0). Ward-Beck Systems is a trademark (Ward-Beck.com - Ward-Beck.ca). */
/**
 * Sends the microphones that are picked on the FADERS strips to the recorder, so that a recording says on what
 * microphone it was made, with nothing to type (WardBeckSystems/WBSps.ca-Site-building-tools#142).
 *
 * Why here: the pick of each strip is kept in this browser, by the number of the strip
 * (Faders.WBSps.ca/web/mic-panel.ts). The Tap cannot read it. A recording needs it by the source, so this joins the pick
 * to the flow that the strip has now.
 *
 * - The declaration says that it is a pick (`picked_on`). What an operator declared at the Tap stays.
 * - Only what was picked goes: with no pattern picked, no pattern is sent, although the strip draws one.
 * - Two strips with one flow and different microphones: nobody knows which one is right, so none is sent.
 * - A browser with no picks sends nothing and takes nothing back: the picks can be in another browser.
 */

/** The storage key of the picks (Faders.WBSps.ca/web/mic-panel.ts). */
const PICKS_KEY = 'xtm.faders.mics';
/** How the origin of a pick on a strip starts. */
const STRIP = 'FADERS channel ';

/** A microphone as it is picked on a strip. */
interface Pick { maker: string; model: string; pattern?: string }
/** One source of POST /api/sprockets/declaration. */
interface PickedSource { flow: string; microphone: Pick | null; picked_on: string }
/** The parts that are read of a strip (GET /api/faders) and of a declared source (GET /api/sprockets/declaration). */
interface Strip { 'ch': number; flow: string }
interface DeclaredSource { flow: string; channel?: number; microphone?: { source: string } }

/** Gives the picks of this browser, by the number of the strip. */
function picksOf(stored: string | null): Record<string, Pick> {
  try {
    const picks = JSON.parse(stored || '{}') as Record<string, Pick>;
    return Object.fromEntries(Object.entries(picks).filter(([, pick]) => pick?.maker && pick.model));
  } catch { return {}; }
}

/** Gives the sources to declare: each picked strip with a flow, and `null` for a flow whose pick is gone. */
export function pickedSources(picks: Record<string, Pick>, strips: Strip[], declared: DeclaredSource[]): PickedSource[] {
  if (!Object.keys(picks).length) return [];
  const found = new Map<string, PickedSource | null>();
  for (const strip of strips) {
    const pick = picks[strip.ch];
    if (!pick || !strip.flow) continue;
    const microphone: Pick = { maker: pick.maker, model: pick.model, ...(pick.pattern ? { pattern: pick.pattern } : {}) };
    const before = found.get(strip.flow);
    const agrees = before === undefined || (before && JSON.stringify(before.microphone) === JSON.stringify(microphone));
    found.set(strip.flow, agrees ? before ?? { flow: strip.flow, microphone, picked_on: `${STRIP}${strip.ch}` } : null);
  }
  const gone = declared
    .filter((source) => !source.channel && source.microphone?.source.startsWith(`picked on ${STRIP}`) && !found.get(source.flow))
    .map((source) => ({ flow: source.flow, microphone: null, picked_on: `${STRIP}strips` }));
  return [...[...found.values()].filter((source) => source !== null), ...gone];
}

/** Sends the picks to the Tap at `tap`. A failure is not told: the recording then has no picked microphone. */
export async function declarePickedMicrophones(tap: string): Promise<void> {
  try {
    const picks = picksOf(localStorage.getItem(PICKS_KEY));
    if (!Object.keys(picks).length) return;
    const read = async (path: string) => (await fetch(`${tap}${path}`, { cache: 'no-store' })).json();
    const [faders, declaration] = await Promise.all([read('/api/faders'), read('/api/sprockets/declaration')]);
    const sources = pickedSources(picks, faders.channels ?? [], declaration.sources ?? []);
    if (!sources.length) return;
    await fetch(`${tap}/api/sprockets/declaration`, { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify({ sources }) });
  } catch {}
}
