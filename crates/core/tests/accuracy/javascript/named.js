import { request } from 'undici';
import pad from 'left-pad';

export async function fetched() { // [[function fetched]]
  await request('/cart');
  return pad('a');
}
