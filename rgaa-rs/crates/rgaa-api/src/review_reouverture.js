;(() => {
  const status = document.querySelector('#reo-status')
  const out = document.querySelector('#reo')
  const add = (parent, tag, text) => {
    const element = document.createElement(tag)
    element.textContent = text
    parent.append(element)
    return element
  }
  const pct = (value) => `${value.toFixed(1)} %`
  fetch('/review/reouverture', {credentials: 'same-origin'})
    .then((response) => {
      if (!response.ok) throw new Error(String(response.status))
      return response.json()
    })
    .then((data) => {
      const g = data.global
      status.textContent = `Global : ${pct(g.taux_reouverture_percent)} (${g.rouvertes} rouvertes, ${g.signalees} signalées, ${g.indeterminables} indéterminables).`
      if (!data.top_10_criteres.length) return
      const table = add(out, 'table', '')
      add(table, 'caption', 'Dix critères au taux de réouverture le plus élevé : priorités des plugins')
      const head = add(add(table, 'thead', ''), 'tr', '')
      for (const label of ['Critère', 'Taux', 'Rouvertes', 'Signalées']) {
        add(head, 'th', label).setAttribute('scope', 'col')
      }
      const body = add(table, 'tbody', '')
      for (const c of data.top_10_criteres) {
        const row = add(body, 'tr', '')
        add(row, 'th', c.critere_id).setAttribute('scope', 'row')
        add(row, 'td', pct(c.taux_reouverture_percent))
        add(row, 'td', String(c.rouvertes))
        add(row, 'td', String(c.signalees))
      }
    })
    .catch(() => {
      status.textContent = 'Taux de réouverture indisponible.'
    })
})()
