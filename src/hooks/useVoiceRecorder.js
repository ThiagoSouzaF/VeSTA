import { useCallback, useEffect, useRef, useState } from 'react';
import { concatChunks, encodeWav, level, MAX_SECONDS, resample, TARGET_RATE } from '../lib/voice';

// Records the microphone as mono PCM and hands back a 16 kHz WAV (Uint8Array) on stop().
// `onLimit` fires when the recording reaches MAX_SECONDS (the caller then stops it).
export function useVoiceRecorder({ onLimit } = {}) {
  const [recording, setRecording] = useState(false);
  const [seconds, setSeconds] = useState(0);
  const [meter, setMeter] = useState(0);
  const live = useRef(null); // { stream, ctx, node, chunks, rate, startedAt, peak, timer }
  const limit = useRef(onLimit);
  limit.current = onLimit;

  const release = useCallback(() => {
    const r = live.current;
    live.current = null;
    if (!r) return;
    clearInterval(r.timer);
    r.node.onaudioprocess = null;
    try {
      r.node.disconnect();
      r.source.disconnect();
    } catch {}
    r.stream.getTracks().forEach((t) => t.stop());
    r.ctx.close().catch(() => {});
    setRecording(false);
    setSeconds(0);
    setMeter(0);
  }, []);

  const start = useCallback(async () => {
    if (live.current) return;
    const stream = await navigator.mediaDevices.getUserMedia({ audio: true });
    try {
      const ctx = new AudioContext();
      const source = ctx.createMediaStreamSource(stream);
      const node = ctx.createScriptProcessor(4096, 1, 1);
      const r = {
        stream,
        ctx,
        source,
        node,
        chunks: [],
        rate: ctx.sampleRate,
        startedAt: Date.now(),
        peak: 0,
        timer: 0,
      };
      node.onaudioprocess = (e) => {
        const block = new Float32Array(e.inputBuffer.getChannelData(0));
        r.chunks.push(block);
        r.peak = Math.max(r.peak * 0.8, level(block));
      };
      source.connect(node);
      node.connect(ctx.destination); // the node only runs while connected; its output is silent
      r.timer = setInterval(() => {
        const s = (Date.now() - r.startedAt) / 1000;
        setSeconds(Math.floor(s));
        setMeter(r.peak);
        if (s >= MAX_SECONDS) limit.current?.();
      }, 100);
      live.current = r;
      setRecording(true);
    } catch (e) {
      stream.getTracks().forEach((t) => t.stop());
      throw e;
    }
  }, []);

  // Ends the recording and returns the WAV, or null when nothing was captured.
  const stop = useCallback(() => {
    const r = live.current;
    if (!r) return null;
    const samples = concatChunks(r.chunks);
    const rate = r.rate;
    release();
    if (samples.length < rate * 0.3) return null; // under 0.3 s: an accidental click
    return encodeWav(resample(samples.subarray(0, rate * MAX_SECONDS), rate, TARGET_RATE), TARGET_RATE);
  }, [release]);

  useEffect(() => release, [release]);
  return { recording, seconds, meter, start, stop, cancel: release };
}
