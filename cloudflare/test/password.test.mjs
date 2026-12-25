import { evictDurableObject, reset, runInDurableObject } from 'cloudflare:test';
import { beforeEach, describe, expect, it } from 'vitest';
import {
  PASSWORD, base64Url, bytesOf, call, cookieOf, navigate, png, sql, store, unlock, upload,
} from './helpers.mjs';

const ROBOTS = 'noindex, nofollow, noimageindex';
const WRONG = 'definitely not it';

beforeEach(async () => { await reset(); });

describe('password form', () => {
  it('is an English page that is never cached or indexed', async () => {
    const id = await upload(png(), { password: PASSWORD });
    const response = await navigate(`/i/${id}`);
    expect(response.status).toBe(200);
    expect(response.headers.get('Content-Type')).toBe('text/html; charset=utf-8');
    expect(response.headers.get('Cache-Control')).toBe('no-store, max-age=0');
    expect(response.headers.get('Vary')).toBe('Cookie');
    expect(response.headers.get('X-Robots-Tag')).toBe(ROBOTS);
    expect(response.headers.get('X-Frame-Options')).toBe('DENY');
    expect(response.headers.get('Content-Security-Policy')).toBe(
      "default-src 'none'; img-src 'self' data:; style-src 'unsafe-inline'; base-uri 'none'; frame-ancestors 'none'; form-action 'self'");
    const html = await response.text();
    expect(html).toContain('<html lang="en">');
    expect(html).toContain('This screenshot is password protected');
    expect(html).toContain(`<form method="post" action="/i/${id}/unlock">`);
    expect(html).toContain('<label for="password">Password</label>');
    expect(html).toMatch(/<input id="password" name="password" type="password" required autofocus minlength="12" maxlength="128"/);
    // The page's stylesheet mentions aria-invalid, so inspect the elements, not the whole document.
    const input = /<input id="password"[^>]*>/.exec(html)[0];
    expect(input).not.toContain('aria-invalid');
    expect(input).not.toContain('aria-describedby');
    expect(html).not.toMatch(/<[a-z][^>]*\brole="alert"/i);
  });

  it('carries the brand and the call to action but none of the actions of the image', async () => {
    const id = await upload(png(), { password: PASSWORD });
    const html = await (await navigate(`/i/${id}`)).text();
    expect(html).toContain('<a class="brand" href="https://ss.isolmaz.com">');
    expect(html).toContain('<a class="btn primary" href="https://ss.isolmaz.com/download">Get isolmaSS — free</a>');
    expect(html).toContain('<footer>Shared with <a href="https://ss.isolmaz.com">isolmaSS</a> · Free screenshot tool for Windows</footer>');
    expect(html).not.toContain('?download=1');
    expect(html).not.toContain('id="copy"');
    expect(html).not.toContain('abuse.cloudflare.com');
    expect(html).not.toContain('<script');
    expect(html).not.toContain('<img');
  });

  it('is Turkish when the browser prefers Turkish', async () => {
    const id = await upload(png(), { password: PASSWORD });
    const html = await (await navigate(`/i/${id}`, { 'Accept-Language': 'tr-TR,tr;q=0.9,en;q=0.8' })).text();
    expect(html).toContain('<html lang="tr">');
    expect(html).toContain('Bu ekran görüntüsü şifreli');
    expect(html).toContain('<label for="password">Şifre</label>');
    expect(html).toContain(`<a class="btn primary" href="https://ss.isolmaz.com/download">isolmaSS'i ücretsiz edinin</a>`);
  });

  it('is shown for the raw address too, because the cookie is scoped to /i/<id>', async () => {
    const id = await upload(png(), { password: PASSWORD });
    const response = await call(`/i/${id}.png`);
    expect(response.headers.get('Content-Type')).toBe('text/html; charset=utf-8');
    expect(await response.text()).toContain(`action="/i/${id}/unlock"`);
  });
});

describe('wrong password', () => {
  it('re-renders the form with 403 and an announced inline error', async () => {
    const id = await upload(png(), { password: PASSWORD });
    const response = await unlock(id, WRONG);
    expect(response.status).toBe(403);
    expect(response.headers.get('Content-Type')).toBe('text/html; charset=utf-8');
    expect(response.headers.get('Cache-Control')).toBe('no-store, max-age=0');
    expect(response.headers.get('Set-Cookie')).toBeNull();
    const html = await response.text();
    expect(html).toContain('<p class="error" id="error" role="alert">Wrong password. Check it and try again.</p>');
    expect(html).toContain('aria-invalid="true" aria-describedby="error"');
    expect(html).toContain(`action="/i/${id}/unlock"`);
  });

  it('is answered in Turkish for a Turkish browser', async () => {
    const id = await upload(png(), { password: PASSWORD });
    const html = await (await unlock(id, WRONG, { 'Accept-Language': 'tr' })).text();
    expect(html).toContain('role="alert">Şifre yanlış. Kontrol edip yeniden deneyin.</p>');
  });

  it('treats a body that is not UTF-8 or a password over 128 characters as wrong', async () => {
    const id = await upload(png(), { password: PASSWORD });
    const binary = await call(`/i/${id}/unlock`, { method: 'POST', body: Uint8Array.of(255, 254, 253) });
    expect(binary.status).toBe(403);
    const long = await unlock(id, 'x'.repeat(129));
    expect(long.status).toBe(403);
    expect(await long.text()).toContain('role="alert"');
  });

  it('treats a form without a password field as an empty, wrong password', async () => {
    const id = await upload(png(), { password: PASSWORD });
    const form = { 'Content-Type': 'application/x-www-form-urlencoded' };
    for (const body of ['other=1', '', 'password=']) {
      const response = await call(`/i/${id}/unlock`, { method: 'POST', headers: form, body });
      expect(response.status).toBe(403);
      expect(response.headers.get('Set-Cookie')).toBeNull();
      expect(await response.text()).toContain('role="alert"');
    }
  });

  it('answers a request without a body with a 400 page', async () => {
    const id = await upload(png(), { password: PASSWORD });
    const response = await call(`/i/${id}/unlock`, { method: 'POST' });
    expect(response.status).toBe(400);
    expect(response.headers.get('Content-Type')).toBe('text/html; charset=utf-8');
    expect(response.headers.get('Set-Cookie')).toBeNull();
    expect(await response.text()).toContain('This request could not be processed.');
  });

  it('never matches a stored hash of the wrong length, which only an older Worker could have written', async () => {
    const id = await upload(png(), { password: PASSWORD });
    await sql('UPDATE images SET password_hash=? WHERE id=?', base64Url(new Uint8Array(16)), id);
    const response = await unlock(id, PASSWORD);
    expect(response.status).toBe(403);
    expect(response.headers.get('Set-Cookie')).toBeNull();
    expect(await response.text()).toContain('role="alert"');
  });

  it('rejects a body over 4 KiB with a 413 page', async () => {
    const id = await upload(png(), { password: PASSWORD });
    const response = await unlock(id, 'x'.repeat(5000));
    expect(response.status).toBe(413);
    expect(response.headers.get('Content-Type')).toBe('text/html; charset=utf-8');
    expect(await response.text()).toContain('This request could not be processed.');
  });
});

describe('correct password', () => {
  it('redirects to the share with a signed, scoped, short-lived cookie', async () => {
    const id = await upload(png(), { password: PASSWORD });
    const response = await unlock(id, PASSWORD);
    expect(response.status).toBe(303);
    expect(response.headers.get('Location')).toBe(`/i/${id}`);
    expect(response.headers.get('Cache-Control')).toBe('no-store, max-age=0');
    expect(response.headers.get('X-Robots-Tag')).toBe(ROBOTS);
    expect(response.headers.get('Set-Cookie')).toMatch(
      new RegExp(`^u=\\d{10}\\.[A-Za-z0-9_-]{43}; Path=/i/${id}; Max-Age=3600; HttpOnly; Secure; SameSite=Lax$`));
    expect(await response.text()).toBe('');
    const expires = Number(cookieOf(response).slice(2).split('.')[0]);
    expect(expires - Date.now() / 1000).toBeGreaterThan(3590);
    expect(expires - Date.now() / 1000).toBeLessThanOrEqual(3600);
  });

  it.each([
    ['an embed of the page address', '', { 'Sec-Fetch-Dest': 'image' }],
    ['no browser hints', '', {}],
    ['a navigation to ?raw=1', '?raw=1', { 'Sec-Fetch-Dest': 'document' }],
    ['a navigation to the raw address', '.png', { 'Sec-Fetch-Dest': 'document' }],
  ])('serves the image to %s carrying the cookie, privately and without storing it', async (_name, suffix, hints) => {
    const bytes = png({ size: 300 });
    const id = await upload(bytes, { password: PASSWORD });
    const cookie = cookieOf(await unlock(id, PASSWORD));
    const response = await call(`/i/${id}${suffix}`, { headers: { Cookie: cookie, ...hints } });
    expect(response.status).toBe(200);
    expect(response.headers.get('Content-Type')).toBe('image/png');
    expect(response.headers.get('Cache-Control')).toBe('private, no-store');
    expect(response.headers.get('Vary')).toBe('Cookie');
    expect(response.headers.get('Content-Length')).toBe('300');
    expect(response.headers.get('X-Robots-Tag')).toBe(ROBOTS);
    expect(response.headers.get('ETag')).toBeNull();
    expect(response.headers.get('Content-Disposition')).toMatch(/^inline; filename="isolmaSS-\d{4}-\d{2}-\d{2}_\d{2}-\d{2}\.png"$/);
    expect(await bytesOf(response)).toEqual(bytes);
  });

  it('shows the share page, with its actions, to a navigation carrying the cookie', async () => {
    const id = await upload(png({ width: 800, height: 600 }), { password: PASSWORD });
    const cookie = cookieOf(await unlock(id, PASSWORD));
    const response = await navigate(`/i/${id}`, { Cookie: cookie });
    expect(response.status).toBe(200);
    expect(response.headers.get('Content-Type')).toBe('text/html; charset=utf-8');
    expect(response.headers.get('Cache-Control')).toBe('no-store, max-age=0');
    expect(response.headers.get('Vary')).toBe('Cookie');
    expect(response.headers.get('X-Robots-Tag')).toBe(ROBOTS);
    expect(response.headers.get('Set-Cookie')).toBeNull();
    const policy = response.headers.get('Content-Security-Policy');
    const [, nonce] = /script-src 'nonce-([A-Za-z0-9_-]{32})'/.exec(policy);
    expect(policy).toBe(
      `default-src 'none'; img-src 'self' data:; style-src 'unsafe-inline'; base-uri 'none'; frame-ancestors 'none'; script-src 'nonce-${nonce}'; form-action 'none'`);
    const html = await response.text();
    const raw = `/i/${id}?raw=1`;
    expect(html).toContain(`<a class="shot" href="${raw}"><img src="${raw}" alt="Shared screenshot" width="800" height="600"></a>`);
    expect(html).toContain(`<a class="btn" href="/i/${id}?download=1">Download</a>`);
    expect(html).toContain(`<a class="btn" href="${raw}" target="_blank" rel="noopener">Open original</a>`);
    expect(html).toContain(`data-url="https://share.test/i/${id}"`);
    expect(html).toContain(`<script nonce="${nonce}">`);
    expect(html).toContain('<a class="btn primary" href="https://ss.isolmaz.com/download">Get isolmaSS — free</a>');
    expect(html).toContain('rel="noopener noreferrer" title="Report abuse to Cloudflare"');
    // No unfurler holds the cookie, so the share must not advertise an image it could not fetch.
    expect(html).not.toContain('og:image');
    expect(html).not.toContain('twitter:image');
    expect(html).not.toContain(`/i/${id}.png`);
  });

  it('counts the unlocked page as a view but not a HEAD of it', async () => {
    const id = await upload(png(), { password: PASSWORD });
    const cookie = cookieOf(await unlock(id, PASSWORD));
    await call(`/i/${id}`, { method: 'HEAD', headers: { Cookie: cookie, 'Sec-Fetch-Dest': 'document' } });
    expect((await sql('SELECT views FROM images WHERE id=?', id))[0].views).toBe(0);
    await navigate(`/i/${id}`, { Cookie: cookie });
    expect((await sql('SELECT views FROM images WHERE id=?', id))[0].views).toBe(1);
  });

  it('serves the download only to a visitor carrying the cookie', async () => {
    const bytes = png({ size: 300 });
    const id = await upload(bytes, { password: PASSWORD });
    const cookie = cookieOf(await unlock(id, PASSWORD));
    for (const path of [`/i/${id}?download=1`, `/i/${id}.png?download=1`]) {
      const response = await navigate(path, { Cookie: cookie });
      expect(response.status).toBe(200);
      expect(response.headers.get('Content-Type')).toBe('image/png');
      expect(response.headers.get('Content-Disposition')).toMatch(/^attachment; filename="isolmaSS-\d{4}-\d{2}-\d{2}_\d{2}-\d{2}\.png"$/);
      expect(response.headers.get('Cache-Control')).toBe('private, no-store');
      expect(response.headers.get('Vary')).toBe('Cookie');
      expect(response.headers.get('ETag')).toBeNull();
      expect(await bytesOf(response)).toEqual(bytes);
    }
  });

  it.each(['raw=1', 'download=1'])('never answers %s with a 304, even for the ETag of the unprotected image', async query => {
    const bytes = png({ size: 300 });
    const id = await upload(bytes, { password: PASSWORD });
    const cookie = cookieOf(await unlock(id, PASSWORD));
    const response = await navigate(`/i/${id}?${query}`, { Cookie: cookie, 'If-None-Match': `"${id}"` });
    expect(response.status).toBe(200);
    expect(response.headers.get('Content-Type')).toBe('image/png');
    expect(response.headers.get('Cache-Control')).toBe('private, no-store');
    expect(response.headers.get('Vary')).toBe('Cookie');
    expect(response.headers.get('ETag')).toBeNull();
    expect(await bytesOf(response)).toEqual(bytes);
  });

  it('answers a download or ?raw=1 without a valid cookie with the password form, never with bytes', async () => {
    const id = await upload(png(), { password: PASSWORD });
    const other = await upload(png(), { password: PASSWORD });
    const foreign = cookieOf(await unlock(other, PASSWORD));
    for (const query of ['download=1', 'raw=1']) {
      for (const headers of [{}, { Cookie: foreign }, { Cookie: 'u=1.short' }]) {
        for (const path of [`/i/${id}?${query}`, `/i/${id}.png?${query}`]) {
          const response = await navigate(path, headers);
          expect(response.headers.get('Content-Type')).toBe('text/html; charset=utf-8');
          expect(response.headers.get('Content-Disposition')).toBeNull();
          expect(await response.text()).toContain(`action="/i/${id}/unlock"`);
        }
      }
    }
  });

  it('keeps working after the Durable Object restarts, because the signing key is stored', async () => {
    const id = await upload(png(), { password: PASSWORD });
    const cookie = cookieOf(await unlock(id, PASSWORD));
    await evictDurableObject(store());
    const response = await call(`/i/${id}`, { headers: { Cookie: cookie } });
    expect(response.headers.get('Content-Type')).toBe('image/png');
  });

  it('is found among other cookies', async () => {
    const id = await upload(png(), { password: PASSWORD });
    const cookie = cookieOf(await unlock(id, PASSWORD));
    const response = await call(`/i/${id}`, { headers: { Cookie: `theme=dark; ${cookie}; other=1` } });
    expect(response.headers.get('Content-Type')).toBe('image/png');
  });

  it('is refused when it is expired, altered, forged or issued for another share', async () => {
    const id = await upload(png(), { password: PASSWORD });
    const other = await upload(png(), { password: PASSWORD });
    const [name, value] = cookieOf(await unlock(id, PASSWORD)).split('=');
    const [expires, signature] = value.split('.');
    const expired = await runInDurableObject(store(), async instance => {
      const past = Math.floor(Date.now() / 1000) - 10;
      return `u=${past}.${base64Url(await instance.unlockSignature(id, past))}`;
    });
    // The first character carries signature bits; the last one only has padding bits that decoding ignores.
    const wrongSignature = `${signature.startsWith('A') ? 'B' : 'A'}${signature.slice(1)}`;
    const attempts = [
      [id, expired],
      [id, `${name}=${Number(expires) + 1000}.${signature}`],
      [id, `${name}=${expires}.${wrongSignature}`],
      [id, `${name}=${expires}.short`],
      [other, `${name}=${value}`],
    ];
    for (const [target, cookie] of attempts) {
      const response = await call(`/i/${target}`, { headers: { Cookie: cookie } });
      expect(response.headers.get('Content-Type')).toBe('text/html; charset=utf-8');
      expect(await response.text()).toContain(`action="/i/${target}/unlock"`);
    }
  });

  it('gives the attempt back, so a success never uses up the hour', async () => {
    const id = await upload(png(), { password: PASSWORD });
    for (let attempt = 0; attempt < 5; attempt++) await unlock(id, WRONG);
    expect((await unlock(id, PASSWORD)).status).toBe(303);
    for (const table of ['password_attempts', 'visitor_attempts']) {
      const [row] = await sql(`SELECT failures FROM ${table} WHERE id=?`, id);
      expect(row.failures).toBe(5);
    }
  });

  it('redirects an unlock of an unprotected share to the share without a cookie', async () => {
    const id = await upload(png());
    const response = await unlock(id, PASSWORD);
    expect(response.status).toBe(303);
    expect(response.headers.get('Location')).toBe(`/i/${id}`);
    expect(response.headers.get('Set-Cookie')).toBeNull();
  });

  it('answers an unlock for an unknown share with the 404 page', async () => {
    const response = await unlock('A'.repeat(32), PASSWORD);
    expect(response.status).toBe(404);
    expect(await response.text()).toContain('This screenshot is no longer available');
    expect((await unlock('short', PASSWORD)).status).toBe(404);
  });
});

describe('attempt limit', () => {
  it('allows 20 wrong attempts per hour, then answers 429 with Retry-After, even for the right password', async () => {
    const id = await upload(png(), { password: PASSWORD });
    for (let attempt = 0; attempt < 20; attempt++) expect((await unlock(id, WRONG)).status).toBe(403);
    for (const password of [WRONG, PASSWORD]) {
      const response = await unlock(id, password);
      expect(response.status).toBe(429);
      expect(response.headers.get('Content-Type')).toBe('text/html; charset=utf-8');
      expect(response.headers.get('Set-Cookie')).toBeNull();
      const wait = Number(response.headers.get('Retry-After'));
      expect(wait).toBeGreaterThan(0);
      expect(wait).toBeLessThanOrEqual(3600);
      const html = await response.text();
      expect(html).toContain('Too many attempts');
      expect(html).toContain('Try again in one hour.');
    }
  });

  it('is Turkish for a Turkish browser', async () => {
    const id = await upload(png(), { password: PASSWORD });
    for (let attempt = 0; attempt < 20; attempt++) await unlock(id, WRONG);
    const html = await (await unlock(id, WRONG, { 'Accept-Language': 'tr' })).text();
    expect(html).toContain('Bir saat sonra yeniden deneyin.');
  });

  it('holds when guesses arrive at the same time', async () => {
    const id = await upload(png(), { password: PASSWORD });
    const responses = await Promise.all(Array.from({ length: 30 }, () => unlock(id, WRONG)));
    const statuses = responses.map(response => response.status);
    expect(statuses.filter(status => status === 403)).toHaveLength(20);
    expect(statuses.filter(status => status === 429)).toHaveLength(10);
  });

  it('counts each share separately', async () => {
    const first = await upload(png(), { password: PASSWORD });
    const second = await upload(png(), { password: PASSWORD });
    for (let attempt = 0; attempt < 21; attempt++) await unlock(first, WRONG);
    expect((await unlock(first, WRONG)).status).toBe(429);
    expect((await unlock(second, WRONG)).status).toBe(403);
  });

  it('counts each address separately, so one visitor cannot lock the others out', async () => {
    const id = await upload(png(), { password: PASSWORD });
    const guesser = { 'CF-Connecting-IP': '203.0.113.7' };
    for (let attempt = 0; attempt < 30; attempt++) await unlock(id, WRONG, guesser);
    expect((await unlock(id, PASSWORD, guesser)).status).toBe(429);
    expect((await unlock(id, PASSWORD, { 'CF-Connecting-IP': '203.0.113.8' })).status).toBe(303);
    // Attempts that were refused anyway do not count against the link.
    const [{ failures }] = await sql('SELECT failures FROM password_attempts WHERE id=?', id);
    expect(failures).toBe(20);
  });

  it('allows 200 wrong attempts per link and hour from all addresses together', async () => {
    const id = await upload(png(), { password: PASSWORD });
    await sql('INSERT INTO password_attempts(id, hour, failures) VALUES(?, ?, 198)', id, Math.floor(Date.now() / 3_600_000));
    const from = last => unlock(id, WRONG, { 'CF-Connecting-IP': `203.0.113.${last}` });
    const statuses = (await Promise.all([1, 2, 3, 4].map(from))).map(response => response.status);
    expect(statuses.sort()).toEqual([403, 403, 429, 429]);
    const refused = await unlock(id, PASSWORD, { 'CF-Connecting-IP': '203.0.113.5' });
    expect(refused.status).toBe(429);
    expect(Number(refused.headers.get('Retry-After'))).toBeGreaterThan(0);
  });

  it('stores the salted hash that counts views instead of the address of a visitor', async () => {
    const id = await upload(png(), { password: PASSWORD });
    await unlock(id, WRONG, { 'CF-Connecting-IP': '203.0.113.7' });
    const [{ visitor }] = await sql('SELECT visitor FROM visitor_attempts');
    expect(visitor).toMatch(/^[A-Za-z0-9_-]{22}$/);
    expect(JSON.stringify(await sql('SELECT * FROM visitor_attempts'))).not.toContain('203.0.113.7');
    const cookie = cookieOf(await unlock(id, PASSWORD, { 'CF-Connecting-IP': '203.0.113.7' }));
    await navigate(`/i/${id}`, { Cookie: cookie, 'CF-Connecting-IP': '203.0.113.7' });
    expect(await sql('SELECT visitor FROM view_marks')).toEqual([{ visitor }]);
  });
});

describe('the address of the form after a wrong password', () => {
  it.each(['GET', 'HEAD'])('leads a %s back to the share', async method => {
    const id = await upload(png(), { password: PASSWORD });
    const response = await call(`/i/${id}/unlock`, { method });
    expect(response.status).toBe(303);
    expect(response.headers.get('Location')).toBe(`/i/${id}`);
    expect(response.headers.get('Cache-Control')).toBe('no-store, max-age=0');
    expect(response.headers.get('X-Robots-Tag')).toBe(ROBOTS);
    expect(response.headers.get('Set-Cookie')).toBeNull();
    expect(await sql('SELECT id FROM password_attempts')).toEqual([]);
  });

  it('refuses other methods and names the allowed ones', async () => {
    const id = await upload(png(), { password: PASSWORD });
    const response = await call(`/i/${id}/unlock`, { method: 'PUT' });
    expect(response.status).toBe(405);
    expect(response.headers.get('Allow')).toBe('GET, HEAD, POST');
    expect(response.headers.get('Content-Type')).toBe('text/html; charset=utf-8');
    expect(await response.text()).toContain('This request could not be processed.');
  });
});
