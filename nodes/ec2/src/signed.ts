import { createHash } from 'node:crypto';
import { verifyMessage } from 'ethers';

/** how far a request's clock may be from ours, either way, in seconds */
export const MAX_SKEW_SECONDS = 60;

/**
 * What a caller signs (with `personal_sign`, so the wallet's EIP-191 framing is added to it):
 *
 *     plap-ec2 v1
 *     POST /ec2/start
 *     1797034352
 *     <sha256 of the body, hex>
 *
 * It names the route and the body, so a signature can't be used for another call, and the time,
 * so it can't be kept and used later. Sent as `x-timestamp` (unix seconds) and `x-signature`
 * (`0x` + 65 bytes, `r || s || v`). There is no `x-address`: who signed is recovered from it.
 */
export function signedMessage(method: string, path: string, timestamp: string, body: string): string {
  const digest = createHash('sha256').update(body).digest('hex');
  return `plap-ec2 v1\n${method} ${path}\n${timestamp}\n${digest}`;
}

/**
 * The address that signed this request, lowercase, or `null` if the signature is missing, doesn't
 * parse, or is too old or too new. That it's an address of ours is `Authority`'s to say.
 */
export function signer(
  request: { method: string; path: string; body: string; timestamp?: string; signature?: string },
  nowSeconds: number,
): string | null {
  const { timestamp, signature } = request;
  if (!timestamp || !signature || !/^\d{1,12}$/.test(timestamp)) return null;
  if (Math.abs(nowSeconds - Number(timestamp)) > MAX_SKEW_SECONDS) return null;
  try {
    const message = signedMessage(request.method, request.path, timestamp, request.body);
    return verifyMessage(message, signature).toLowerCase();
  } catch {
    return null;
  }
}
