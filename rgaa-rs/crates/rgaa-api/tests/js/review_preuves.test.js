const assert = require('node:assert/strict')
const fs = require('node:fs')
const test = require('node:test')
const vm = require('node:vm')

const source = fs.readFileSync(new URL('../../src/review_preuves.js', `file://${__filename}`), 'utf8')

class Element {
  constructor(tag) {
    this.tagName = tag
    this.children = []
    this.attributes = {}
    this.listeners = {}
    this.style = {}
    this.value = ''
    this._text = ''
  }

  append(...items) { this.children.push(...items) }
  replaceChildren(...items) { this.children = items; this._text = '' }
  setAttribute(name, value) { this.attributes[name] = value }
  addEventListener(name, callback) { this.listeners[name] = callback }
  set textContent(value) { this._text = value; this.children = [] }
  get textContent() { return this._text + this.children.map((child) => typeof child === 'string' ? child : child.textContent).join('') }
}

async function render(preuves) {
  const elements = new Map(['#audit', '#preuves', '#preuves-status', '#audit-id'].map((id) => [id, new Element('div')]))
  elements.get('#audit-id').value = 'audit-1'
  const document = {
    querySelector: (selector) => elements.get(selector),
    createElement: (tag) => new Element(tag),
  }
  vm.runInNewContext(source, { document, fetch: async () => ({ ok: true, json: async () => preuves }) })
  await elements.get('#audit').listeners.submit()
  await new Promise((resolve) => setImmediate(resolve))
  return elements
}

test('renders contrast measurements as review evidence and escapes content', async () => {
  const elements = await render([{
    plugin: 'contrast', tests: ['1.4.1'], portee: 'Mesuree', sujet: { Element: { selecteur: '<script>alerte</script>' } },
    mesures: { etape: 'A', etat: 'repos', ratio: 3.2, seuil: 4.5 },
  }])
  const output = elements.get('#preuves').textContent
  assert.match(output, /PreuveContraste/)
  assert.match(output, /3,2:1/)
  assert.match(output, /<script>alerte<\/script>/)
  assert.equal(elements.get('#preuves').children[0].children[1].tagName, 'article')
  assert.doesNotMatch(output, /conforme/i)
})

test('renders image evidence and an explicitly absent accessible name', async () => {
  const elements = await render([{
    plugin: 'images', tests: ['1.1.1'], portee: 'Mesuree', sujet: { Element: { selecteur: 'img.hero' } },
    mesures: { nom_accessible: '', type_noeud: 'img', occurrences_site: 1, regles: [] },
  }])
  const output = elements.get('#preuves').textContent
  assert.match(output, /PreuveImage/)
  assert.match(output, /Nom accessibleabsent/)
  assert.match(output, /Règlesaucune/)
  assert.doesNotMatch(output, /conforme/i)
})

test('reports an absent plugin proof without implying compliance', async () => {
  const elements = await render([])
  const status = elements.get('#preuves-status').textContent
  assert.match(status, /Aucune preuve des plugins contraste ou images/)
  assert.doesNotMatch(status, /conforme/i)
  assert.equal(elements.get('#preuves').children.length, 0)
})
