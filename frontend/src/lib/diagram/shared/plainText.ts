// Text other people wrote, made safe to look at.

/** Control, invisible format and bidirectional characters, which can hide or
 *  reorder the text around them: the set the daemon refuses in a holder's
 *  name (`is_unsafe_char`). */
const MISLEADING = new RegExp(
  "[\\u{0}-\\u{8}\\u{b}\\u{c}\\u{e}-\\u{1f}\\u{7f}-\\u{9f}\\u{ad}\\u{600}-\\u{605}\\u{61c}\\u{6dd}\\u{70f}" +
    "\\u{890}\\u{891}\\u{8e2}\\u{180e}\\u{200b}-\\u{200f}\\u{2028}-\\u{202e}\\u{2060}-\\u{206f}\\u{feff}" +
    "\\u{fff9}-\\u{fffb}\\u{110bd}\\u{110cd}\\u{13430}-\\u{1343f}\\u{1bca0}-\\u{1bca3}\\u{1d173}-\\u{1d17a}" +
    "\\u{e0001}\\u{e0020}-\\u{e007f}]",
  "gu",
);

/** `text` without them; tabs and line breaks stay. */
export const plain = (text: string): string => text.replace(MISLEADING, "");

/** `diagram` as it is shown; what is saved again is the original. */
export function plainDiagram<T extends { title: string; description: string; tags: string[]; body?: string }>(diagram: T): T {
  const { title, description, tags, body } = diagram;
  const shown = { ...diagram, title: plain(title), description: plain(description), tags: tags.map(plain) };
  return body === undefined ? shown : { ...shown, body: plain(body) };
}
