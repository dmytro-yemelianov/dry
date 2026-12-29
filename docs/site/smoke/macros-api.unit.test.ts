// @vitest-environment node
import { describe, expect, it } from 'vitest';
import { onRequestGet, onRequestPost } from '../../../functions/api/macros';

const post = async (body: object) => {
  const request = new Request('http://localhost/api/macros', { method: 'POST', body: JSON.stringify(body) });
  const response = await (onRequestPost as any)({ request });
  return { status: response.status, body: await response.json() };
};

describe('/api/macros does not report success without motion (#402)', () => {
  it.each([
    'adaptive_purge_line',
    'coasting_seam_wipe',
    'chamber_heatsoak',
    'timelapse_park_shutter',
    'laser_ramp_leadin',
  ])(
    'refuses %s',
    async (id) => {
      const { status, body } = await post({ macro_id: id });
      expect(status).toBe(501);
      expect(body.success).toBe(false);
      expect(body.error).toMatch(/#402/);
      expect(body.error).not.toMatch(/adaptive_purge_line and/);
      expect(body).not.toHaveProperty('compiled_macro');
    },
  );

  it.each(['no_such', 'toString'])('refuses the unknown macro %s', async (id) => {
    const { status, body } = await post({ macro_id: id });
    expect(status).toBe(404);
    expect(body.success).toBe(false);
  });

  it('still compiles nozzle_prime_blob', async () => {
    const { status, body } = await post({ macro_id: 'nozzle_prime_blob' });
    expect(status).toBe(200);
    expect(body.compiled_macro).toMatch(/G1 /);
  });

  it('has no macro to compile when none is named', async () => {
    expect((await post({})).status).toBe(501);
  });

  it('marks the five as unavailable in the catalog', async () => {
    const catalog = await (await (onRequestGet as any)({})).json();
    const available = catalog.macros.filter((m: any) => m.available !== false).map((m: any) => m.id);
    expect(available).toEqual(['nozzle_prime_blob']);
    expect(catalog.count).toBe(6);
  });
});
