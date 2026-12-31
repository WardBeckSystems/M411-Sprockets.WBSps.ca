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
 * - A strip has two inputs (XTM (Ward-Beck XTM console) #429), each with its own source and its own pick. The pick of
 *   input 2 goes with the source of input 2, also while the strip hears input 1.
 */

/** The storage key of the picks (Faders.WBSps.ca/web/mic-panel.ts). */
const PICKS_KEY = 'xtm.faders.mics';
/** The storage key of the picks on the second input of the strips. */
const SECOND_PICKS_KEY = 'xtm.faders.microphones.second';
/** How the origin of a pick on a strip starts. */
const STRIP = 'FADERS channel ';

/** A microphone as it is picked on a strip. */
interface Pick { maker: string; model: string; pattern?: string }
/** One source of POST /api/sprockets/declaration. */
interface PickedSource { flow: string; microphone: Pick | null; picked_on: string }
/** The parts that are read of a strip (GET /api/faders) and of a declared source (GET /api/sprockets/declaration). */
interface Strip { 'ch': number; flow: string; second?: { flow: string } }
interface DeclaredSource { flow: string; channel?: number; microphone?: { source: string } }

/** Gives the picks of this browser, by the number of the strip. */
function picksOf(stored: string | null): Record<string, Pick> {
  try {
    const picks = JSON.parse(stored || '{}') as Record<string, Pick>;
    return Object.fromEntries(Object.entries(picks).filter(([, pick]) => pick?.maker && pick.model));
  } catch { return {}; }
}

/** One input of a strip that has a pick and a flow. */
interface PickedInput { flow: string; pick: Pick; origin: string }

/** Gives the inputs of the strips that have a pick and a flow: input 1 with `picks`, input 2 with `secondPicks`. */
function pickedInputs(picks: Record<string, Pick>, secondPicks: Record<string, Pick>, strips: Strip[]): PickedInput[] {
  return strips.flatMap((strip) => [
    { flow: strip.flow, pick: picks[strip.ch], origin: `${STRIP}${strip.ch}` },
    { flow: strip.second?.flow ?? '', pick: secondPicks[strip.ch], origin: `${STRIP}${strip.ch} input 2` },
  ]).filter((input): input is PickedInput => !!input.pick && !!input.flow);
}

/**
 * Gives the sources to declare: each picked input of a strip with a flow, and `null` for a flow whose pick is gone.
 * `secondPicks` are the picks on the second input of the strips.
 */
export function pickedSources(picks: Record<string, Pick>, strips: Strip[], declared: DeclaredSource[], secondPicks: Record<string, Pick> = {}): PickedSource[] {
  if (!Object.keys(picks).length && !Object.keys(secondPicks).length) return [];
  const found = new Map<string, PickedSource | null>();
  for (const { flow, pick, origin } of pickedInputs(picks, secondPicks, strips)) {
    const microphone: Pick = { maker: pick.maker, model: pick.model, ...(pick.pattern ? { pattern: pick.pattern } : {}) };
    const before = found.get(flow);
    const agrees = before === undefined || (before && JSON.stringify(before.microphone) === JSON.stringify(microphone));
    found.set(flow, agrees ? before ?? { flow, microphone, picked_on: origin } : null);
  }
  const gone = declared
    .filter((source) => !source.channel && source.microphone?.source.startsWith(`picked on ${STRIP}`) && !found.get(source.flow))
    .map((source) => ({ flow: source.flow, microphone: null, picked_on: `${STRIP}strips` }));
  return [...[...found.values()].filter((source) => source !== null), ...gone];
}

/** Sends the picks to the Tap at `tap`. A failure is not told: the recording then has no picked microphone. */
export async function declarePickedMicrophones(tap: string): Promise<void> {
  try {
    const picks = picksOf(localStorage.getItem(PICKS_KEY)), secondPicks = picksOf(localStorage.getItem(SECOND_PICKS_KEY));
    if (!Object.keys(picks).length && !Object.keys(secondPicks).length) return;
    const read = async (path: string) => (await fetch(`${tap}${path}`, { cache: 'no-store' })).json();
    const [faders, declaration] = await Promise.all([read('/api/faders'), read('/api/sprockets/declaration')]);
    const sources = pickedSources(picks, faders.channels ?? [], declaration.sources ?? [], secondPicks);
    if (!sources.length) return;
    await fetch(`${tap}/api/sprockets/declaration`, { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify({ sources }) });
  } catch {}
}
