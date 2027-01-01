/*! Copyright (c) 2016 Tony Kuzub, contributor and maintainer (i@like.audio). Licensed under the Apache License, Version 2.0 (http://www.apache.org/licenses/LICENSE-2.0). Ward-Beck Systems is a trademark (Ward-Beck.com - Ward-Beck.ca). */
/**
 * Tests which microphones go to the recorder from the picks on the FADERS strips (web/picked-microphones.ts), with the
 * two inputs of a strip (XTM (Ward-Beck XTM console) #429).
 *
 *     node test/picked-microphones.test.mjs
 *
 * It needs Node 24 (it loads the TypeScript file as it is) and nothing else: no browser and no Audio Tap.
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import { pickedSources } from '../web/picked-microphones.ts';

const FIRST = { maker: 'A', model: 'ONE' }, SECOND = { maker: 'B', model: 'TWO', pattern: 'cardioid' };

test('a strip with one input sends its pick with its flow, as before the second input', () => {
  assert.deepEqual(pickedSources({ 3: FIRST }, [{ ch: 3, flow: 'a' }], []), [{ flow: 'a', microphone: FIRST, picked_on: 'FADERS channel 3' }]);
  assert.deepEqual(pickedSources({}, [{ ch: 3, flow: 'a' }], []), []);
});

test('the pick of input 2 goes with the source of input 2', () => {
  const strips = [{ ch: 3, flow: 'a', second: { flow: 'b' } }];
  assert.deepEqual(pickedSources({ 3: FIRST }, strips, [], { 3: SECOND }), [
    { flow: 'a', microphone: FIRST, picked_on: 'FADERS channel 3' },
    { flow: 'b', microphone: SECOND, picked_on: 'FADERS channel 3 input 2' },
  ]);
  // Only input 2 has a pick: it still goes.
  assert.deepEqual(pickedSources({}, strips, [], { 3: SECOND }), [{ flow: 'b', microphone: SECOND, picked_on: 'FADERS channel 3 input 2' }]);
  // Input 2 has no source: its pick has no flow to go with.
  assert.deepEqual(pickedSources({}, [{ ch: 3, flow: 'a', second: { flow: '' } }], [], { 3: SECOND }), []);
});

test('one flow on two inputs with different microphones: none is sent', () => {
  assert.deepEqual(pickedSources({ 3: FIRST }, [{ ch: 3, flow: 'a', second: { flow: 'a' } }], [], { 3: SECOND }), []);
});

test('a pick that is gone is taken back', () => {
  const declared = [{ flow: 'b', microphone: { source: 'picked on FADERS channel 3 input 2' } }];
  assert.deepEqual(pickedSources({ 3: FIRST }, [{ ch: 3, flow: 'a', second: { flow: 'b' } }], declared), [
    { flow: 'a', microphone: FIRST, picked_on: 'FADERS channel 3' },
    { flow: 'b', microphone: null, picked_on: 'FADERS channel strips' },
  ]);
});
