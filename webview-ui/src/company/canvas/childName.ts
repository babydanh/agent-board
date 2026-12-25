/**
 * The name a child is shown under: an animal, fixed by its ids. Only for the eye; what the app and
 * the conductor say to each other keeps the ids, titles and branches. Pure.
 */

const NAMES = [
  'Hải Ly',
  'Cánh Cam',
  'Kiến Lửa',
  'Ong Mật',
  'Tắc Kè',
  'Rái Cá',
  'Vẹt Xanh',
  'Gấu Trúc',
  'Chồn Hương',
  'Hươu Sao',
  'Sóc Nâu',
  'Cá Heo',
  'Nhím Xù',
  'Cò Trắng',
  'Bọ Ngựa',
  'Chuồn Kim',
  'Sên Biển',
  'Mèo Rừng',
  'Sáo Đá',
  'Ve Sầu',
  'Đom Đóm',
  'Chim Ruồi',
  'Thỏ Ngọc',
  'Ếch Cốm',
] as const;

/** Its children are numbered in turn, so as many as there are names never share one. */
export function childName(orchestraId: string, jobId: string): string {
  const number = Number(/\d+$/.exec(jobId)?.[0] ?? jobId.length);
  const start = [...orchestraId].reduce((sum, letter) => sum + letter.charCodeAt(0), 0);
  return NAMES[(start + number) % NAMES.length]!;
}
