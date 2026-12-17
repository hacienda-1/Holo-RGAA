// Depuis rgaa-seo avec Playwright disponible, lancer node tests/comparaison.pw.mjs.
import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { chromium } from 'playwright'

const sites = ['a', 'b'].map((site, index) => ({
  site, date: '2026-12-17', exclues: 0,
  pages: ['prix', 'contact', 'help', 'faq'].map(path => ({
    url: 'https://' + site + '.test/' + path, h1: path, lang: 'fr',
    preuves: { O01: { present: index === 0, sujet: path, valeurs: { titre: 'test' } } }
  }))
}))
const source = readFileSync(new URL('../src/comparaison.html', import.meta.url), 'utf8')
const browser = await chromium.launch()
try {
  const page = await browser.newPage({ viewport: { width: 360, height: 800 } })
  await page.setContent(source.replace('DONNEES_ICI', JSON.stringify(sites)))
  const statut = () => page.getByRole('status').textContent()
  const listes = page.getByRole('combobox')
  const confirmer = page.getByRole('button')
  assert.equal(await listes.nth(2).inputValue(), '')
  assert.match(await statut(), /2 paire.*suspendu/)
  await confirmer.click()
  assert.match(await statut(), /1. a · 2\/2/)
  await listes.first().selectOption('1')
  assert.equal(await confirmer.isDisabled(), true)
  assert.doesNotMatch(await statut(), /1. a/)
  await listes.first().selectOption('')
  assert.match(await statut(), /1 paire.*suspendu/)
  await confirmer.click()
  assert.match(await statut(), /1. a · 1\/1/)
} finally {
  await browser.close()
}
