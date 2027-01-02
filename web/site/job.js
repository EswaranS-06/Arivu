// Follows a job of the AI service (GET /api/jobs/ID) until it ends.
import { get } from './api.js';

const POLL_MS = 3000;

/**
 * Asks about `job` until it is done or failed. The job runs on the server, so stopping
 * here does not stop it. tick(seconds, trouble) runs every second while it runs.
 * end(job) gets the finished job; gone() means the server no longer has it.
 * Returns a function that stops asking.
 */
export function follow(job, { tick, end, gone }) {
  let since = Date.now() - (job.seconds || 0) * 1000;
  let trouble = '';
  let stopped = false;
  let next = null;
  const beat = () => tick((Date.now() - since) / 1000, trouble);
  const clock = setInterval(beat, 1000);
  const stop = () => { stopped = true; clearTimeout(next); clearInterval(clock); };

  async function ask() {
    try {
      const now = await get(`/jobs/${job.id}`);
      if (stopped) return;
      if (now.state !== 'running') { stop(); return end(now); }
      since = Date.now() - now.seconds * 1000;
      trouble = '';
    } catch (error) {
      if (stopped || error.code === 'signed_out') return;
      // Replaced by a newer job, or lost in a restart.
      if (error.status === 404) { stop(); return gone(); }
      trouble = `${error.message} Trying again.`;
    }
    beat();
    next = setTimeout(ask, POLL_MS);
  }

  beat();
  next = setTimeout(ask, job.seconds ? 1000 : POLL_MS);
  return stop;
}

/** "40 s", "3 min", "2 min 5 s". */
export function duration(seconds) {
  const all = Math.max(0, Math.round(seconds));
  const minutes = Math.floor(all / 60);
  const rest = all % 60;
  return minutes ? `${minutes} min${rest ? ` ${rest} s` : ''}` : `${rest} s`;
}
