import { readFileSync } from 'node:fs'
import { defineConfig } from 'vite'
import react from '@vitejs/plugin-react'
import tailwindcss from '@tailwindcss/vite'

const packageJson = JSON.parse(
  readFileSync(new URL('./package.json', import.meta.url), 'utf8'),
) as { version: string }

// Tailwind 4 writes its breakpoints in Media Queries Level 4 range syntax
// (`@media (width>=1120px)`). WebKit older than Safari 16.4 drops such a block
// whole, and with it every breakpoint: no sidebar, phone layout on a desktop
// screen. `min-width`/`max-width` means the same thing and is understood
// everywhere.
// A strict bound is exclusive in range syntax (`width < 900px` stops below
// 900), but `max-width: 900px` includes 900, so a `max-*` and the matching
// `*` rule would both apply at exactly that width.
const below = (value: string) => `calc(${value.trim()} - 0.02px)`
const above = (value: string) => `calc(${value.trim()} + 0.02px)`

const legacyMediaParams = (params: string) =>
  params
    // `width OP value` …
    .replace(/\(\s*width\s*>=\s*([^()]+)\)/g, '(min-width: $1)')
    .replace(/\(\s*width\s*>\s*([^()]+)\)/g, (_match, value: string) => `(min-width: ${above(value)})`)
    .replace(/\(\s*width\s*<=\s*([^()]+)\)/g, '(max-width: $1)')
    .replace(/\(\s*width\s*<\s*([^()]+)\)/g, (_match, value: string) => `(max-width: ${below(value)})`)
    // … and the same comparison written the other way round: `value OP width`.
    .replace(/\(\s*([^()]+?)\s*>=\s*width\s*\)/g, '(max-width: $1)')
    .replace(/\(\s*([^()]+?)\s*>\s*width\s*\)/g, (_match, value: string) => `(max-width: ${below(value)})`)
    .replace(/\(\s*([^()]+?)\s*<=\s*width\s*\)/g, '(min-width: $1)')
    .replace(/\(\s*([^()]+?)\s*<\s*width\s*\)/g, (_match, value: string) => `(min-width: ${above(value)})`)

// Any parenthesised condition that still compares `width` with a range
// operator: leftovers of the rewrite, and chained ranges like
// `(40rem <= width < 64rem)`, which min-/max-width cannot express.
const RANGE_MEDIA = /\([^()]*\bwidth\b[^()]*[<>][^()]*\)/

// Only @media preludes are rewritten (container queries are a different
// feature and stay untouched), so only they are checked for leftovers.
const legacyMediaCss = (css: string) => {
  let remaining = false
  const output = css.replace(/@media([^{]*)\{/g, (_match, params: string) => {
    const next = legacyMediaParams(params)
    if (RANGE_MEDIA.test(next)) remaining = true
    return `@media${next}{`
  })
  return { output, remaining }
}

// The dev server hands the compiled stylesheet through PostCSS…
const legacyMediaPostcss = () => ({
  postcssPlugin: 'bamboo-legacy-media-queries',
  Once(root: {
    walkAtRules: (name: string, visit: (rule: { params: string }) => void) => void
  }) {
    root.walkAtRules('media', (rule) => {
      rule.params = legacyMediaParams(rule.params)
    })
  },
})

// Tauri loads the bundle from the custom protocol, so every asset URL has to
// be relative.
export default defineConfig({
  plugins: [
    react(),
    tailwindcss(),
    {
      name: 'bamboo-legacy-media-queries',
      // …and the production build writes the finished stylesheet itself, after
      // every other plugin had its turn.
      enforce: 'post' as const,
      generateBundle(_options, bundle) {
        for (const file of Object.values(bundle)) {
          if (file.type !== 'asset' || !file.fileName.endsWith('.css')) continue
          const source =
            typeof file.source === 'string'
              ? file.source
              : file.source instanceof Uint8Array
                ? new TextDecoder().decode(file.source)
                : null
          if (source === null) continue
          const { output, remaining } = legacyMediaCss(source)
          // A plugin-order change would otherwise bring the dead breakpoints
          // back silently, and only on old WebKit where nobody looks.
          if (remaining) {
            this.error(`${file.fileName} still has a range media query; it would break the layout on old WebKit`)
          }
          file.source = typeof file.source === 'string' ? output : new TextEncoder().encode(output)
        }
      },
    },
  ],
  css: { postcss: { plugins: [legacyMediaPostcss()] } },
  define: {
    __APP_VERSION__: JSON.stringify(packageJson.version),
  },
  base: './',
  clearScreen: false,
  server: {
    port: 5173,
    strictPort: true,
  },
  build: {
    outDir: 'dist',
  },
})
