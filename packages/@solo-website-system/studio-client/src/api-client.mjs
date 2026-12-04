// HTTP API client for Studio assets (streaming), sync, auth, and publish jobs (#75).

export class StudioApiClient {
  #baseUrl;
  #fetch;
  #getHeaders;

  constructor({ baseUrl = '', fetchImpl = globalThis.fetch, getHeaders = null } = {}) {
    if (typeof fetchImpl !== 'function') {
      throw new TypeError('fetchImpl must be a function');
    }
    this.#baseUrl = baseUrl.replace(/\/$/, '');
    this.#fetch = fetchImpl;
    this.#getHeaders = getHeaders;
  }

  async #request(path, init = {}) {
    const customHeaders = typeof this.#getHeaders === 'function' ? await this.#getHeaders() : {};
    const headers = new Headers(customHeaders || {});
    if (init.headers) {
      for (const [k, v] of new Headers(init.headers).entries()) {
        headers.set(k, v);
      }
    }
    return this.#fetch(`${this.#baseUrl}${path}`, {
      credentials: 'include',
      ...init,
      headers,
    });
  }

  async #json(path, init = {}) {
    const res = await this.#request(path, init);
    const text = await res.text();
    let parsed = null;
    try {
      parsed = text ? JSON.parse(text) : null;
    } catch {
      parsed = { raw: text };
    }
    if (!res.ok) {
      const msg = parsed?.message || parsed?.error || `HTTP ${res.status}`;
      const err = new Error(`studio_api_error: ${msg}`);
      err.status = res.status;
      err.payload = parsed;
      throw err;
    }
    return parsed;
  }

  health() {
    return this.#json('/api/health');
  }

  getAuthSession() {
    return this.#json('/auth/session');
  }

  listAssets(workspace, site) {
    return this.#json(`/api/sites/${encodeURIComponent(workspace)}/${encodeURIComponent(site)}/assets`);
  }

  /**
   * Stream asset bytes directly into `/api/sites/{ws}/{site}/assets/{sha256}`
   * without mandatory full-buffer copies. Supports ReadableStream, Blob, or Uint8Array.
   */
  uploadAsset(workspace, site, sha256, body, { contentType = 'application/octet-stream', signal = undefined } = {}) {
    return this.#json(
      `/api/sites/${encodeURIComponent(workspace)}/${encodeURIComponent(site)}/assets/${encodeURIComponent(sha256)}`,
      {
        method: 'PUT',
        headers: {
          'content-type': contentType,
        },
        body,
        duplex: typeof ReadableStream !== 'undefined' && body instanceof ReadableStream ? 'half' : undefined,
        signal,
      },
    );
  }

  /**
   * Fetch a streaming asset response without forcing buffered memory copies.
   */
  async streamAsset(workspace, site, sha256, { signal = undefined } = {}) {
    const res = await this.#request(
      `/api/sites/${encodeURIComponent(workspace)}/${encodeURIComponent(site)}/assets/${encodeURIComponent(sha256)}`,
      { method: 'GET', signal },
    );
    if (!res.ok) {
      throw new Error(`asset_fetch_error: HTTP ${res.status}`);
    }
    return { response: res, stream: res.body };
  }

  deleteAsset(workspace, site, sha256) {
    return this.#json(
      `/api/sites/${encodeURIComponent(workspace)}/${encodeURIComponent(site)}/assets/${encodeURIComponent(sha256)}`,
      { method: 'DELETE' },
    );
  }

  syncHttp(workspace, site, payload) {
    return this.#json(
      `/api/sites/${encodeURIComponent(workspace)}/${encodeURIComponent(site)}/sync`,
      {
        method: 'POST',
        headers: { 'content-type': 'application/json' },
        body: JSON.stringify(payload),
      },
    );
  }

  getSyncState(workspace, site, sinceSeq = 0) {
    return this.#json(
      `/api/sites/${encodeURIComponent(workspace)}/${encodeURIComponent(site)}/sync?since_seq=${encodeURIComponent(String(sinceSeq))}`,
    );
  }

  createPublishJob(workspace, site, manifest) {
    return this.#json(
      `/api/sites/${encodeURIComponent(workspace)}/${encodeURIComponent(site)}/publish`,
      {
        method: 'POST',
        headers: { 'content-type': 'application/json' },
        body: JSON.stringify(manifest),
      },
    );
  }

  listPublishJobs(workspace, site) {
    return this.#json(
      `/api/sites/${encodeURIComponent(workspace)}/${encodeURIComponent(site)}/publish`,
    );
  }

  getPublishStatus(workspace, site, jobId) {
    return this.#json(
      `/api/sites/${encodeURIComponent(workspace)}/${encodeURIComponent(site)}/publish/${encodeURIComponent(jobId)}`,
    );
  }

  /**
   * Download a verified revision-pinned `SWSBNDL1` export artifact (#80).
   */
  async downloadPublishArtifact(workspace, site, jobId, { signal = undefined } = {}) {
    const res = await this.#request(
      `/api/sites/${encodeURIComponent(workspace)}/${encodeURIComponent(site)}/publish/${encodeURIComponent(jobId)}/artifact`,
      { method: 'GET', signal },
    );
    if (!res.ok) {
      throw new Error(`artifact_download_error: HTTP ${res.status}`);
    }
    const bytes = new Uint8Array(await res.arrayBuffer());
    return {
      response: res,
      bytes,
      revisionId: res.headers.get('X-SWS-Revision-Id'),
      manifestSha256: res.headers.get('X-SWS-Manifest-Sha256'),
    };
  }
}
