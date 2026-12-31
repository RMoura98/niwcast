'use strict';
// Niwcast's own drawings, on an 18 x 18 grid. A command's `symbol` is one of these names, or an emoji.
(() => {
const SHAPES = {
  heart: 'M9 15S2.500 11 2.500 6.500A3.200 3.200 0 0 1 9 5a3.200 3.200 0 0 1 6.500 1.500C15.500 11 9 15 9 15z',
  back: 'M11 4 6 9l5 5', menu: 'M3 7h12M3 11h7',
  clipboard: 'M6 4H4.5v11h9V4H12M6 2.5h6v3H6z',
  emoji: 'M16 9A7 7 0 1 1 2 9a7 7 0 0 1 14 0M6 11c1.5 2 4.5 2 6 0M6.5 7v.01M11.5 7v.01',
  settings: 'M3 5h6m3 0h3M3 13h3m3 0h6M9 3v4M6 11v4', log: 'M5 2.5h5l3 3v10H5zM7.5 8.5h3M7.5 11.5h3',
  quit: 'M9 2.5v6M5 5a6 6 0 1 0 8 0', about: 'M16 9A7 7 0 1 1 2 9a7 7 0 0 1 14 0M9 8.5v4M9 5.5v.01',
  link: 'M7.5 10.5l3-3M8 5.5l1.5-1.5a3 3 0 0 1 4.5 4.5L12.5 10M10 12.5 8.5 14A3 3 0 0 1 4 9.5L5.5 8',
  right: 'M3.5 9h11M10.5 5l4 4-4 4',
  chevron: 'M5 7l4 4 4-4',
  document: 'M4.5 2.5h5.5l3.5 3.5v9.5h-9zM10 2.5V6h3.5M7 9.5h4M7 12h4',
  types: 'M7 4.5h8M7 9h8M7 13.5h8M3 4.5v.01M3 9v.01M3 13.5v.01',
  grid: 'M2.5 2.5h13v13h-13zM2.5 7h13M2.5 11h13M7 2.5v13M11 2.5v13',
  film: 'M2.5 3.5h13v11h-13zM6 3.5v11M12 3.5v11M2.5 9h13',
  dropper: 'M10.5 5.5l2 2L6 14l-3 1 1-3zM9.5 4.5l4 4M11.5 6.5l2-2a1.4 1.4 0 0 0-2-2l-2 2',
  at: 'M12 9a3 3 0 1 1-6 0 3 3 0 0 1 6 0c0 3 3.5 2.5 3.5-.5A6.5 6.5 0 1 0 12.5 14.5',
  globe: 'M16 9A7 7 0 1 1 2 9a7 7 0 0 1 14 0M2 9h14M9 2c4 4 4 10 0 14M9 2c-4 4-4 10 0 14',
  paw: 'M9 9c2.5 0 4.5 2 4.5 4 0 2.5-3 1.5-4.5 1.5S4.5 15.5 4.5 13c0-2 2-4 4.5-4M3.5 8.5v.01M7 5v.01M11 5v.01M14.5 8.5v.01',
  food: 'M9 15.5 3 5c3.5-2.5 8.5-2.5 12 0zM8 7.5v.01M10.5 9v.01',
  game: 'M5 5.5h8c2 0 3 7.5 1.5 7.5S12 11 11 11H7c-1 0-2 2-3.5 2S3 5.5 5 5.5M6.5 7v2.5M5.25 8.25h2.5M11.5 8.25v.01',
  plane: 'M15.5 2.5 2.5 8l5 2.5L10 15.5zM15.5 2.5l-8 8',
  bulb: 'M7 13.5c0-2-2.5-3-2.5-6a4.5 4.5 0 0 1 9 0c0 3-2.5 4-2.5 6zM7.5 15.8h3',
  hash: 'M7 3 5.5 15M12.5 3 11 15M3.5 6.5h11.5M3 11.5h11.5',
  flag: 'M4 15.5v-13h10L11.5 6l2.5 3.5H4',
  arrow: 'M4.5 13.5l9-9M6.5 4.5h7v7',
  money: 'M12.5 6C12 4 6 3.5 6 6.5S12.5 8.5 12.5 11.5 6 14.5 5.5 12M9 2.5v13',
  root: 'M2.5 9.5h2L7 14.5 10 3.5h5.5',
  triangle: 'M9 3.5 15.5 14.5h-13z',
  key: 'M7 7V5a2 2 0 1 0-2 2h8a2 2 0 1 0-2-2v8a2 2 0 1 0 2-2H5a2 2 0 1 0 2 2V7',
  text: 'M4 5h10M4 9h10M4 13h6', app: 'M3 3h5v5H3zM10 3h5v5h-5zM3 10h5v5H3zM10 10h5v5h-5z',
  open: 'M7 4H4v10h10v-3M10 3.5h4.5V8M14 4 8 10', copy: 'M6.5 6.5h8v8h-8zM4 11.5h-.5v-8h8V4',
  folder: 'M2.5 5h5l1.5 2h6.5v7.5h-13z', shield: 'M9 2.5 14.5 5v4c0 3.5-2.5 5.5-5.5 6.5C6 14.5 3.5 12.5 3.5 9V5z',
  image: 'M2.5 3.5h13v11h-13zM3 12.5l3.5-4 3 3 2-2 3.5 3.5M11.5 6.5v.01', trash: 'M3.5 5h11M7 5V3h4v2M5 5l.7 10h6.6L13 5',
  play: 'M6 3.5 14 9l-8 5.5z',
  mic: 'M9 2.5a2 2 0 0 0-2 2V9a2 2 0 0 0 4 0V4.5a2 2 0 0 0-2-2M4.5 9a4.5 4.5 0 0 0 9 0M9 13.5V16',
  camera: 'M2.5 5.5H6L7 4h4l1 1.5h3.5V14h-13zM11.5 9.5a2.5 2.5 0 1 1-5 0 2.5 2.5 0 0 1 5 0',
  calendar: 'M3 4h12v11H3zM3 7.5h12M6 2.5v3M12 2.5v3',
  clock: 'M16 9A7 7 0 1 1 2 9a7 7 0 0 1 14 0M9 5v4l3 2',
  chat: 'M3 3.5h12V12H8l-3.5 3v-3H3z',
  star: 'M9 2.5 11 6.7l4.6.6-3.4 3.2.9 4.6L9 12.9l-4.1 2.2.9-4.6-3.4-3.2 4.6-.6z',
  search: 'M12 7.5a4.5 4.5 0 1 1-9 0 4.5 4.5 0 0 1 9 0M11 11l4 4',
  edit: 'M3 15l1-4 7.5-7.5 3 3L7 14z',
  plus: 'M9 3.5v11M3.5 9h11',
  check: 'M3.5 9.5 7 13l7.5-8',
  close: 'M4.5 4.5l9 9M13.5 4.5l-9 9',
  refresh: 'M14.5 9a5.5 5.5 0 1 1-2-4.2M14.5 2.5V6H11',
  lock: 'M4 8h10v7H4zM6 8V5.5a3 3 0 0 1 6 0V8',
  file: 'M5 2.5h5l3 3v10H5z',
  code: 'M6 5 2.5 9 6 13M12 5l3.5 4-3.5 4',
  eye: 'M1.5 9s3-5 7.5-5 7.5 5 7.5 5-3 5-7.5 5-7.5-5-7.5-5M11 9a2 2 0 1 1-4 0 2 2 0 0 1 4 0', share: 'M9 11V2.5M6 5l3-3 3 3M5 8H3.5v7.5h11V8H13',
  wave: 'M3 8v2M6 5.5v7M9 3v12M12 5.5v7M15 8v2', archive: 'M2.5 3.5h13v3.5h-13zM3.5 7v8h11V7M7.5 10h3',
  stop: 'M5.5 5.5h7v7h-7z', mute: 'M3 7v4h2.5L9 14V4L5.5 7zM12 7l4 4M16 7l-4 4', micoff: 'M7 9V5a2 2 0 0 1 4 0v4a2 2 0 0 1-4 0M4.5 9a4.5 4.5 0 0 0 9 0M9 13.5V16M3 3l12 12', warning: 'M9 2.5 16.5 15h-15zM9 7v4M9 13v.01',
  puzzle: 'M3 6h3.5a1.7 1.7 0 1 1 3 0H13v3a1.7 1.7 0 1 1 0 3v3H3z',
  calculator: 'M4 2.5h10v13H4zM6.5 5h5v2.5h-5zM6.5 10v.01M9 10v.01M11.5 10v.01M6.5 12.8v.01M9 12.8v.01M11.5 12.8v.01',
  letters: 'M2.5 13.5 6 4.5l3.5 9M3.8 10.5h4.4M15 13.5V8M15 10.8a2.2 2.7 0 1 1-4.4 0 2.2 2.7 0 0 1 4.4 0',
  wand: 'M3 15 10.5 7.5M12.5 2.5v3M12.5 8.5v3M8.5 5.5h2M14.5 5.5h2M4.5 3.5v2M3.5 4.5h2',
  translate: 'M2.5 4.5h8M6.5 2.5v2M9 4.5c-.5 3-3 5.5-6 6.5M4 6.5c1 2 3 3.5 5 4M8.5 15.5l3.5-8 3.5 8M9.8 12.8h4.4',
  summary: 'M3 5h12M3 9h8M3 13h5M13 10v5M11 13l2 2 2-2',
  chart: 'M3 15V9M7 15V4M11 15v-4M15 15V6',
  volume: 'M3 7v4h2.5L9 14V4L5.5 7zM11.5 6.5a3.5 3.5 0 0 1 0 5',
  moon: 'M14 11A6 6 0 0 1 7 4a6 6 0 1 0 7 7',
  window: 'M2.5 4h13v10h-13zM2.5 7h13', minimize: 'M2.5 4h13v10h-13zM6 11h6',
  display: 'M2.5 3h13v9h-13zM9 12v3M6 15h6', screensaver: 'M2.5 4h13v10h-13zM5 6.5h8v5H5z', desktop: 'M2.5 3h9v7.500h-9zM6.5 13.5v1.500h9V7H14',
  logout: 'M8 3H3.5v12H8M7 9h8M12 6l3 3-3 3', eject: 'M9 3.5l5.5 7h-11zM3.5 14h11', next: 'M4.5 4l7 5-7 5zM13.5 4v10', previous: 'M13.5 4l-7 5 7 5zM4.5 4v10',
  speaker: 'M5 7v4h2.500L11 14V4L7.5 7z', 'volume-low': 'M4 7v4h2.500L10 14V4L6.5 7zM12.5 7.500a2.5 2.5 0 0 1 0 3', 'volume-high': 'M2 7v4h2.500L8 14V4L4.5 7zM10.5 7a3 3 0 0 1 0 4M13 5a6 6 0 0 1 0 8',
  louder: 'M2 7v4h2.500L8 14V4L4.5 7zM10.5 9h5M13 6.500v5', quieter: 'M2 7v4h2.500L8 14V4L4.5 7zM10.5 9h5', contrast: 'M16 9A7 7 0 1 1 2 9a7 7 0 0 1 14 0M9 2v14M12 3v12M14.5 5v8',
  eyeoff: 'M1.5 9s3-5 7.5-5 7.5 5 7.5 5-3 5-7.5 5-7.5-5-7.5-5M11 9a2 2 0 1 1-4 0 2 2 0 0 1 4 0M3.5 15l11-12', bluetooth: 'M5 5.500l8 7L9 16V2l4 3.5-8 7',
  'trash-empty': 'M3.5 5h11M7 5V3h4v2M5 5l.7 10h6.600L13 5M7.5 8.500l3 3M10.5 8.500l-3 3',
};
Object.assign(SHAPES, { admin: SHAPES.shield, paste: SHAPES.clipboard, 'copy-path': SHAPES.copy, plain: SHAPES.text, 'copy-text': SHAPES.document, 'open-file': SHAPES.open, favorite: SHAPES.star, 'copy-calculation': SHAPES.copy, expression: SHAPES.copy, 'put-answer': SHAPES.search, 'refresh-rates': SHAPES.refresh, configure: SHAPES.settings, 'delete-all': SHAPES.trash,
  'move-up': 'M9 14.5v-11M4.5 8 9 3.5 13.5 8', 'move-down': 'M9 3.5v11M4.5 10 9 14.5 13.5 10', delete: SHAPES.trash, pin: 'M9 11v4.5M6 3h6l-1 4 2 4H5l2-4z', quicklinks: SHAPES.link });
const drawing = (name) => {
  const svg = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
  svg.setAttribute('viewBox', '0 0 18 18');
  const path = document.createElementNS('http://www.w3.org/2000/svg', 'path');
  path.setAttribute('d', SHAPES[name]);
  svg.append(path);
  return svg;
};
window.niwcast = { ...window.niwcast, SHAPES, drawing };
})();
