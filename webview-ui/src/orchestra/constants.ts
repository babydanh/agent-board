/** Tunables of the Orchestra page. Colours live in orchestra.css. */
export const RETRY_FIRST_MS = 500;
export const RETRY_MAX_MS = 8_000;
/** A command the server has not acknowledged by then counts as not sent. */
export const ACK_TIMEOUT_MS = 10_000;
/** The server closes a socket that sends a larger frame. */
export const FRAME_MAX_BYTES = 64 * 1024;
export const LOG_MAX_LINES = 500;
/** Bytes of one upload frame; as base64 with its envelope it stays under FRAME_MAX_BYTES. */
export const UPLOAD_CHUNK_BYTES = 45_000;
/** How the server closes a shared link that is over (or never was), and one with no place left. */
export const LINK_OVER = [4404, 4410];
export const LINK_FULL = 4429;
/** Conductors have this many colours; the first four also have a face of their own. */
export const LOOKS = 8;
export const OWN_FACES = 4;

export const NOT_SENT = 'Chưa gửi được, bấm lại nhé';
export const TOO_LONG = 'Dài quá, cắt bớt giúp mình';
export const SIGN_IN = 'Claude Code chưa đăng nhập. Mở terminal, gõ claude rồi /login.';
