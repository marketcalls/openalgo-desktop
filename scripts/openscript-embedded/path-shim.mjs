/** Desktop: `node:path` for the conformance adapter in QuickJS: `join` only. */

export function join(...parts) {
  const segments = []
  for (const part of parts.join('/').split('/')) {
    if (part === '' || part === '.') continue
    if (part === '..' && segments.length > 0 && segments[segments.length - 1] !== '..') {
      segments.pop()
    } else {
      segments.push(part)
    }
  }
  const joined = segments.join('/')
  return parts[0]?.startsWith('/') ? `/${joined}` : joined || '.'
}
