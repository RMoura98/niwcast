// The drawings these pages use beside the app's own in icons.js. Drawn for Niwcast on the same 18 by 18 grid.
const GLYPHS = {
  note: 'M4 2.500h10v13H4zM6.500 6h5M6.500 9h5M6.500 12h3',
  stack: 'M3 7.500h12v7.500H3zM4.500 5h9M6 2.500h6',
  fit: 'M9 2v14M6.500 4.500 9 2l2.500 2.500M6.500 13.500 9 16l2.500-2.500M2.500 9h3.500M12 9h3.500',
  link: 'M7.500 10.500a3 3 0 0 0 4.200 0l2.400-2.400a3 3 0 0 0-4.200-4.200L8.800 5M10.500 7.500a3 3 0 0 0-4.200 0L3.900 9.900a3 3 0 0 0 4.200 4.200L9.200 13',
  brush: 'M15 3 8.500 9.500M8 9.200c1.200.3 1.900 1.200 1.800 2.400C9.600 14 7 15.500 3 15c1.500-.8 1.500-1.800 1.700-3.100C5 10 6.500 8.800 8 9.200z',
  size: 'M2 14 5.500 5 9 14M3.200 11h4.600M10.500 14l2.500-6 2.500 6M11.300 12h3.400',
  bold: 'M5.500 3.500H9a2.700 2.700 0 0 1 0 5.400H5.500zM5.500 8.900h4.200a2.800 2.800 0 0 1 0 5.600H5.500zM6.300 3.500v11',
  italic: 'M8 3.500h5M5 14.500h5M10.500 3.500l-3 11',
  strike: 'M12.500 5.500C12 4.200 10.700 3.500 9 3.500c-2 0-3.500 1-3.500 2.700 0 1.300 1 2 2.500 2.500M5.300 12c.5 1.600 1.900 2.500 3.700 2.500 2.100 0 3.700-1 3.700-2.800 0-.6-.2-1.100-.5-1.500M3 9h12',
  braces: 'M7 3C5 3 5.500 5 5.500 6.500S4.500 9 3.500 9c1 0 2 1 2 2.500S5 15 7 15M11 3c2 0 1.500 2 1.500 3.500s1 2.500 2 2.500c-1 0-2 1-2 2.500s.5 3.500-1.500 3.500',
  quote: 'M3.500 3.500v11M7 5h8M7 9h8M7 13h5',
  numbers: 'M8 4.500h7M8 9h7M8 13.500h7M3 3.500l1.200-.7v3.900M2.800 11.500c.4-.9 2.300-.8 2.200.4-.1.900-1.400 1.500-2.200 2.600h2.400',
  bullets: 'M7.500 4.500H15M7.500 9H15M7.500 13.500H15M3.500 4.500h.01M3.500 9h.01M3.500 13.500h.01',
  tasks: 'M9 5h6M9 13h6M2.500 5 4 6.500 6.800 3.500M2.500 13 4 14.500 6.800 11.500',
  chevron: 'M6 7.500 9 10.500l3-3',
};
export function glyph(name) {
  if (!GLYPHS[name]) return window.niwcast.drawing(name);
  const node = (tag, attributes) => {
    const made = document.createElementNS('http://www.w3.org/2000/svg', tag);
    for (const [k, v] of Object.entries(attributes)) made.setAttribute(k, v);
    return made;
  };
  const svg = node('svg', { viewBox: '0 0 18 18', 'aria-hidden': 'true' });
  svg.append(node('path', { d: GLYPHS[name] }));
  return svg;
}
