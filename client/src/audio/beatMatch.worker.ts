/** Timers and the sound search of beat matching: a hidden tab's own timers only run once a second. */
import { locate } from './beatMatch';
import type { WorkerRequest, WorkerReply } from './beatMatchTools';

const reply = (message: WorkerReply) => (self as unknown as { postMessage: (m: WorkerReply) => void }).postMessage(message);

self.onmessage = ({ data }: MessageEvent<WorkerRequest>) => {
  if ('sleep' in data) setTimeout(() => reply({ id: data.id, result: null }), data.sleep);
  else reply({ id: data.id, result: locate(...data.locate) });
};
