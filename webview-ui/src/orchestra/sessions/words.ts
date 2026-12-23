/** The longest name the page's own forms take. */
const NAME_CHARS = 16;

export const folderOf = (path: string) => path.split(/[\\/]/).filter(Boolean).at(-1) ?? '';

export const nameFor = (folder: string) => folderOf(folder).slice(0, NAME_CHARS) || 'Phiên cũ';
