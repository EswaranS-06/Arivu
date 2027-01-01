// Talks to the data service. The contract is in docs/WEB.md.

export class ApiError extends Error {
  constructor(status, body) {
    super(body?.error?.message || 'Something went wrong. Try again.');
    this.status = status;
    this.code = body?.error?.code || 'unknown';
    this.seconds = body?.seconds ?? body?.error?.seconds;
    this.current = body?.current;
  }
}

/** Fires 'signed-out' on window when the session has ended. */
export async function api(method, path, body) {
  const options = { method, headers: {}, credentials: 'same-origin', cache: 'no-store' };
  if (method !== 'GET') {
    options.headers['X-Arivu'] = '1';
    options.headers['Content-Type'] = 'application/json';
    options.body = JSON.stringify(body ?? {});
  }
  let response;
  try {
    response = await fetch(`/api${path}`, options);
  } catch {
    throw new ApiError(0, { error: { code: 'offline', message: 'Cannot reach Arivu. Check that it is running and that you are on its network.' } });
  }
  const answer = await response.json().catch(() => null);
  if (response.ok) return answer;
  const failure = new ApiError(response.status, answer);
  if (failure.code === 'signed_out') window.dispatchEvent(new Event('signed-out'));
  throw failure;
}

export const get = path => api('GET', path);
export const post = (path, body) => api('POST', path, body);
export const put = (path, body) => api('PUT', path, body);
/** query({q: 'a b', limit: 5}) gives "?q=a%20b&limit=5". */
export const query = values => '?' + Object.entries(values).map(([k, v]) => `${k}=${encodeURIComponent(v)}`).join('&');
