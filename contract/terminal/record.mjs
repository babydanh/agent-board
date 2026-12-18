// Corpus recorder for the terminal snapshot spike (task 2.1, design §7).
//
// Every scenario is synthetic and scripted (no real sessions, so no secrets):
// colours, cursor moves, erase with background colour, alternate screen,
// wide CJK/emoji/Vietnamese text, line wrap, scroll regions, scrollback,
// modes and a Claude-Code-like TUI redraw.
//
//   node contract/terminal/record.mjs            raw streams  -> corpus/<name>.<cols>x<rows>.bin
//   node contract/terminal/record.mjs --pty      also through a real PTY (ConPTY on Windows)
//                                                -> corpus/<name>.<conpty|pty>.<cols>x<rows>.bin
//   node contract/terminal/record.mjs --only a,b only these scenarios
//   node contract/terminal/record.mjs --emit <name>  (internal) write one scenario to stdout
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const CORPUS = path.join(HERE, 'corpus');
const ESC = '\x1b';
const CSI = '\x1b[';
const BEL = '\x07';
const ST = '\x1b\\';

const range = (n) => Array.from({ length: n }, (_, i) => i);
const sgr = (...params) => `${CSI}${params.join(';')}m`;
const cup = (row, col) => `${CSI}${row};${col}H`;

function sgrColors() {
  let s = 'basic fg: ';
  for (const i of range(8)) s += `${sgr(30 + i)}c${i}${sgr(90 + i)}b${i}`;
  s += `${sgr(0)}\r\nbasic bg: `;
  for (const i of range(8)) s += `${sgr(40 + i)} ${i} ${sgr(100 + i)} ${i} `;
  s += `${sgr(0)}\r\n`;
  for (const row of range(8)) {
    for (const col of range(32)) s += `${sgr(48, 5, row * 32 + col)}  `;
    s += `${sgr(0)}\r\n`;
  }
  for (const i of range(64))
    s += `${sgr(38, 2, i * 4, 255 - i * 4, 128)}${sgr(48, 2, 0, i * 2, 64)}▀`;
  s += `${sgr(0)}\r\n`;
  const styles = [1, 2, 3, 4, 5, 7, 8, 9, 53, 21, '4:3'];
  for (const st of styles) s += `${CSI}${st}mS${st}${sgr(0)} `;
  s += `\r\n${sgr(1, 3, 4, 31, 47)}combo${sgr(22)}no-bold${sgr(23)}no-italic${sgr(24)}no-ul${sgr(39)}def-fg${sgr(49)}def-bg${sgr(0)}`;
  s += `\r\n${CSI}38:2::255:100:0mcolon truecolor${sgr(0)} ${CSI}38:5:208mcolon 256${sgr(0)}\r\n`;
  // Leave a non-default pen: a late attach must keep colouring what comes next.
  return `${s}${sgr(1, 35)}pen left magenta bold`;
}

function cursorErase() {
  let s = range(24)
    .map((i) => `row ${String(i).padStart(2, '0')} ${'abcdefghijklmnopqrstuvwxyz'.repeat(3)}`)
    .join('\r\n');
  s += `${cup(3, 10)}${sgr(44)}${CSI}K${cup(4, 20)}${CSI}1K${cup(5, 1)}${CSI}2K${sgr(0)}`;
  s += `${cup(6, 5)}${sgr(41)}${CSI}5X${sgr(0)}${cup(7, 3)}${CSI}4@INS${cup(8, 3)}${CSI}6P`;
  s += `${cup(9, 1)}${CSI}2L${cup(14, 1)}${CSI}1M`;
  s += `${cup(15, 40)}${ESC}7${cup(1, 1)}top${ESC}8saved-restored${CSI}s${cup(2, 70)}x${CSI}u!`;
  s += `${cup(16, 10)}${CSI}3A${CSI}4C${CSI}2B${CSI}6Dmoved${cup(18, 1)}x${CSI}5b`;
  s += `${cup(20, 30)}${sgr(42)}${CSI}J${sgr(0)}${cup(10, 30)}`;
  return s;
}

function shellThenTui() {
  let s = '$ ls --color\r\n';
  for (const i of range(10))
    s += `${sgr(1, 34)}dir${i}${sgr(0)}  ${sgr(32)}script${i}.sh${sgr(0)}  file${i}.txt\r\n`;
  s += '$ fake-tui';
  s += `${CSI}?1049h${CSI}?25l${CSI}H${CSI}2J`;
  s += `${sgr(7)}${' FAKE TUI v1 '.padEnd(80)}${sgr(0)}`;
  s += `${cup(3, 5)}┌${'─'.repeat(40)}┐`;
  for (const i of range(10)) {
    const sel = i === 3 ? sgr(48, 5, 24, 1) : '';
    s += `${cup(4 + i, 5)}│${sel}${` item ${i}`.padEnd(40)}${sgr(0)}│`;
  }
  s += `${cup(14, 5)}└${'─'.repeat(40)}┘`;
  s += `${cup(24, 1)}${sgr(48, 2, 40, 40, 90)}${' q quit  ↑↓ move  enter open'.padEnd(80)}${sgr(0)}`;
  return `${s}${cup(7, 12)}`;
}

function wideUnicode() {
  return [
    'CJK: 中文字符测试 日本語 한국어',
    'Emoji: 😀 👍🏽 👨‍👩‍👧 🇻🇳 ❤️ ✅',
    'Tiếng Việt: Xin chào, thế giới! Đường phố Hà Nội',
    // Decomposed (NFD) marks: base letter followed by combining characters.
    'NFD: Vie\u{302}\u{323}t Nam e\u{301}',
    `${'x'.repeat(39)}中wraps-after-wide`,
    `╭──╮ ${sgr(41)}漢字${sgr(0)} ${sgr(1, 33)}tô màu${sgr(0)}`,
  ].join('\r\n');
}

function lineWrap() {
  let s = '';
  for (const i of range(100))
    s += `${sgr(31 + (Math.floor(i / 7) % 6))}${String.fromCharCode(97 + (i % 26))}`;
  s += `${sgr(0)}\r\n${'='.repeat(40)}\r\n${sgr(46)}${' bg wrapped '.repeat(5)}${sgr(0)}\r\n`;
  // Exactly one full row and no newline: the cursor is left in the pending-wrap state.
  return `${s}${'0123456789'.repeat(4)}`;
}

function scrollRegion() {
  let s = range(24)
    .map((i) => `line ${i}`)
    .join('\r\n');
  s += `${CSI}5;20r${cup(20, 1)}`;
  for (const i of range(10)) s += `\n\rscrolled ${i}`;
  s += `${cup(5, 1)}${ESC}M${ESC}M${ESC}Mreverse-indexed`;
  s += `${CSI}2S${CSI}1T${cup(10, 1)}${CSI}2L${cup(15, 1)}${CSI}1M${cup(12, 10)}`;
  return s;
}

function scrollback() {
  let s = '';
  for (const i of range(300)) {
    const tail = i % 50 === 0 ? 'w'.repeat(150) : '.'.repeat(i % 60);
    s += `${sgr(30 + (i % 8))}${String(i).padStart(4, '0')}${sgr(0)} some text ${tail}\r\n`;
  }
  return `${s}$ `;
}

function tuiRedraw() {
  const orange = sgr(38, 2, 215, 119, 87);
  const grey = sgr(38, 5, 244);
  let s = `${CSI}?2004h${CSI}?1h${ESC}=${CSI}?1004h`;
  s += `${orange}╭${'─'.repeat(50)}╮${sgr(0)}\r\n`;
  s += `${orange}│${sgr(0)} ✻ Welcome to Fake Code!${' '.repeat(26)}${orange}│${sgr(0)}\r\n`;
  s += `${orange}╰${'─'.repeat(50)}╯${sgr(0)}\r\n\r\n`;
  s += `${sgr(48, 5, 236)}> sửa lỗi đăng nhập giúp tôi${sgr(0)}\r\n\r\n`;
  s += `⏺ ${sgr(1)}Đã xem${sgr(0)} ${sgr(38, 5, 246)}src/auth.ts${sgr(0)} và ${sgr(3)}login()${sgr(0)}.\r\n\r\n`;
  const spin = '·✢✳✶✻✽';
  for (const f of range(15)) {
    s += `${CSI}?2026h`;
    if (f > 0) s += `${CSI}5A`;
    s += `\r${CSI}2K${orange}${spin[f % spin.length]}${sgr(0)} Thinking… (${f}s · ↑ ${f * 80} tokens)\r\n`;
    s += `\r${CSI}2K\r\n`;
    s += `\r${CSI}2K${grey}╭${'─'.repeat(98)}╮${sgr(0)}\r\n`;
    s += `\r${CSI}2K${grey}│${sgr(0)} > ${'gõ tiếp'.slice(0, f % 8)}${' '.repeat(95 - (f % 8))}${grey}│${sgr(0)}\r\n`;
    s += `\r${CSI}2K${grey}╰${'─'.repeat(98)}╯${sgr(0)}\r\n`;
    s += `${CSI}?2026l`;
  }
  s += `${sgr(2)}  ? for shortcuts${sgr(0)}`;
  return `${s}${CSI}3A${CSI}12G`;
}

function modes() {
  let s = `${CSI}?1000h${CSI}?1006h${CSI}?1004h${CSI}?2004h${ESC}=${CSI}5 q`;
  s += 'insert here: [] end\r\n';
  s += `${cup(1, 15)}${CSI}4hINSERTED${CSI}4l`;
  s += `${cup(3, 1)}${CSI}?7l${'no-wrap '.repeat(12)}${CSI}?7h`;
  s += `${cup(5, 1)}${CSI}?7l${CSI}4hautowrap off and insert on at snapshot time`;
  return `${s}${CSI}?25l`;
}

function controls() {
  let s = `${ESC}#8${cup(1, 1)}${CSI}2Ka\tb\tc\td${cup(2, 1)}${CSI}2Kabc\b\bX\rY${BEL}`;
  s += `${ESC}]0;fake title${BEL}${cup(3, 1)}${CSI}2K${ESC}]8;;https://example.invalid/doc${ST}link${ESC}]8;;${ST} after`;
  s += `${cup(4, 1)}${ESC}(0lqqqk${cup(5, 1)}x   x${cup(6, 1)}mqqqj${ESC}(B`;
  s += `${cup(7, 1)}${ESC})0\x0eqqqq\x0f plain${cup(8, 20)}${ESC}H${cup(8, 1)}\ttabstop`;
  return `${s}${cup(12, 40)}`;
}

function altOverScrollback() {
  let s = range(60)
    .map((i) => `history ${i} ${'#'.repeat(i % 30)}`)
    .join('\r\n');
  s += `${CSI}?1049h${CSI}H${CSI}2J${sgr(30, 47)}${' small tui '.padEnd(40)}${sgr(0)}`;
  s += `${cup(5, 3)}${sgr(1)}center${sgr(0)}${cup(10, 1)}status${cup(5, 9)}`;
  return s;
}

export const SCENARIOS = {
  'sgr-colors': { cols: 80, rows: 24, build: sgrColors },
  'cursor-erase': { cols: 80, rows: 24, build: cursorErase },
  'alt-screen-active': { cols: 80, rows: 24, build: shellThenTui },
  'alt-screen-exited': {
    cols: 80,
    rows: 24,
    build: () => `${shellThenTui()}${CSI}?1049l${CSI}?25h\r\n$ echo done\r\ndone\r\n$ `,
  },
  'wide-unicode': { cols: 40, rows: 10, build: wideUnicode },
  'line-wrap': { cols: 40, rows: 10, build: lineWrap },
  'scroll-region': { cols: 80, rows: 24, build: scrollRegion },
  scrollback: { cols: 80, rows: 24, build: scrollback },
  'tui-redraw': { cols: 100, rows: 30, build: tuiRedraw },
  modes: { cols: 80, rows: 24, build: modes },
  controls: { cols: 80, rows: 24, build: controls },
  'alt-over-scrollback': { cols: 40, rows: 10, build: altOverScrollback },
};

function recordRaw(name, { cols, rows, build }) {
  const file = path.join(CORPUS, `${name}.${cols}x${rows}.bin`);
  fs.writeFileSync(file, Buffer.from(build(), 'utf-8'));
  return file;
}

/** Runs this script with --emit inside a real PTY and keeps the bytes the PTY produced. */
async function recordPty(name, { cols, rows }) {
  const { default: pty } = await import('node-pty');
  const kind = process.platform === 'win32' ? 'conpty' : 'pty';
  const env = Object.fromEntries(
    ['PATH', 'SystemRoot'].filter((k) => process.env[k]).map((k) => [k, process.env[k]]),
  );
  const child = pty.spawn(process.execPath, [fileURLToPath(import.meta.url), '--emit', name], {
    name: 'xterm-256color',
    cols,
    rows,
    cwd: HERE,
    env,
  });
  const chunks = [];
  child.onData((data) => chunks.push(Buffer.from(data, 'utf-8')));
  await new Promise((resolve) => child.onExit(resolve));
  // ConPTY may flush its last frame just after the child exits.
  await new Promise((resolve) => setTimeout(resolve, 300));
  const file = path.join(CORPUS, `${name}.${kind}.${cols}x${rows}.bin`);
  fs.writeFileSync(file, Buffer.concat(chunks));
  return file;
}

async function main(argv) {
  const emit = argv.indexOf('--emit');
  if (emit >= 0) {
    const scenario = SCENARIOS[argv[emit + 1]];
    if (!scenario) throw new Error(`unknown scenario ${argv[emit + 1]}`);
    process.stdout.write(Buffer.from(scenario.build(), 'utf-8'));
    // Stay alive briefly so the PTY renders everything before the child exits.
    await new Promise((resolve) => setTimeout(resolve, 500));
    return;
  }
  const onlyAt = argv.indexOf('--only');
  const only = onlyAt >= 0 ? argv[onlyAt + 1].split(',') : Object.keys(SCENARIOS);
  fs.mkdirSync(CORPUS, { recursive: true });
  for (const name of only) {
    const scenario = SCENARIOS[name];
    if (!scenario) throw new Error(`unknown scenario ${name}`);
    console.log(path.relative(process.cwd(), recordRaw(name, scenario)));
    if (argv.includes('--pty'))
      console.log(path.relative(process.cwd(), await recordPty(name, scenario)));
  }
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  main(process.argv.slice(2))
    .catch((err) => {
      console.error(err instanceof Error ? err.message : err);
      process.exitCode = 1;
    })
    // node-pty keeps its ConPTY pipes referenced after the child exits; end explicitly.
    .finally(() => process.argv.includes('--pty') && process.exit());
}
