;(() => {
  // PreuveContraste et PreuveImage (P-09 §3, #426) : mesures des plugins, jamais un statut (R3).
  const audit = document.querySelector('#audit')
  const out = document.querySelector('#preuves')
  const status = document.querySelector('#preuves-status')
  const add = (parent, tag, text) => {
    const element = document.createElement(tag)
    element.textContent = text
    parent.append(element)
    return element
  }
  const nombre = (v, n = 2) => v.toLocaleString('fr-FR', {maximumFractionDigits: n})
  const mesure = (v, suffixe = '', n = 2) => (typeof v === 'number' ? nombre(v, n) + suffixe : 'non mesuré')
  const IMAGES = ['image/png', 'image/jpeg', 'image/webp', 'image/gif']
  const ETAPES = {A: 'mesure CSS', B: 'mesure sur pixels', C: 'composant non textuel'}
  const ETATS = {repos: 'repos', hover: 'survol', focus: 'focus'}
  const suspect = (p) => Boolean(p.indice && p.indice.Suspect)
  const indice = (p) => {
    if (suspect(p)) return 'Suspect : ' + p.indice.Suspect.raison
    if (p.indice && p.indice.Rassurant) return 'Rassurant : ' + p.indice.Rassurant.raison
    return 'Neutre'
  }
  const sujet = (p) => {
    const s = p.sujet || {}
    if (s.Element) return s.Element.selecteur
    if (s.Media) return s.Media.url
    return 'page entière'
  }
  const portee = (p) => (p.portee === 'Mesuree' ? 'mesurée' : 'estimée')
  function liste(parent, lignes) {
    const dl = add(parent, 'dl', '')
    for (const [terme, valeur] of lignes) {
      add(dl, 'dt', terme)
      add(dl, 'dd', valeur)
    }
    return dl
  }
  function vignette(parent, p, alt) {
    const a = (p.artefacts || []).find((x) => x.contenu_base64 && IMAGES.includes(x.media_type))
    if (!a) return
    const figure = add(parent, 'figure', '')
    const img = add(figure, 'img', '')
    img.setAttribute('src', 'data:' + a.media_type + ';base64,' + a.contenu_base64)
    img.setAttribute('alt', alt)
    add(figure, 'figcaption', a.nom + ' · empreinte ' + a.sha256)
  }
  function contraste(article, p) {
    const m = p.mesures || {}
    add(article, 'h3', 'PreuveContraste · ' + sujet(p))
    const lignes = [
      ['Tests', p.tests.join(', ')],
      ['Portée', portee(p)],
      ['Étape', ETAPES[m.etape] || String(m.etape)],
      ['État', ETATS[m.etat] || String(m.etat)],
      ['Ratio', mesure(m.ratio, ':1')],
      ['Seuil', typeof m.seuil === 'number' ? nombre(m.seuil) + ':1' : 'sans objet'],
      ['Texte', typeof m.taille_px === 'number'
        ? nombre(m.taille_px, 1) + ' px, graisse ' + (m.graisse ?? 'inconnue') + (m.texte_grand ? ', texte grand' : '')
        : 'sans objet'],
      ['Indice de revue', indice(p)],
    ]
    if (m.raison) lignes.push(['Raison', m.raison])
    liste(article, lignes)
    for (const [libelle, couleur] of [['Couleur du texte', m.couleur_avant], ['Couleur du fond', m.couleur_fond]]) {
      if (!couleur) continue
      const ligne = add(article, 'p', '')
      const pastille = add(ligne, 'span', '')
      pastille.className = 'swatch'
      pastille.setAttribute('aria-hidden', 'true')
      pastille.style.background = couleur
      ligne.append(libelle + ' : ' + couleur)
    }
    vignette(article, p, 'Capture de l’élément mesuré ' + sujet(p))
  }
  // Le plugin images émet une preuve par volet (règles, OCR, CLIP, CAPTCHA) : seule la preuve
  // des règles porte le contexte du nœud, rattaché aux autres par `empreinte_entree`.
  const volet = (m) => (m.ocr ? 'ocr' : m.clip ? 'clip' : m.captcha ? 'captcha' : 'regles')
  function image(article, p, contextes) {
    const m = p.mesures || {}
    const ctx = volet(m) === 'regles' ? m : contextes.get(p.empreinte_entree)
    add(article, 'h3', 'PreuveImage · ' + sujet(p))
    const nom = !ctx ? 'non transmis par cette preuve' : ctx.nom_accessible ? '« ' + ctx.nom_accessible + ' »' : 'absent'
    const lignes = [
      ['Tests', p.tests.join(', ')],
      ['Portée', portee(p)],
      ['Nom accessible', nom + (ctx && ctx.dans_lien ? ' (dans un lien)' : '')],
    ]
    if (ctx) lignes.push(['Nœud', String(ctx.type_noeud || 'inconnu')], ['Occurrences sur le site', String(ctx.occurrences_site ?? 0)])
    if (volet(m) === 'regles') lignes.push(['Règles', (m.regles || []).join(', ') || 'aucune'])
    if (m.ocr) {
      lignes.push(['Texte OCR', m.ocr.texte || m.ocr.preuve_manquante || 'aucun'],
        ['Couverture OCR', mesure(m.ocr.couverture)], ['Confiance OCR', mesure(m.ocr.confiance)])
    }
    if (m.clip) {
      const c = m.clip
      const sousAncre = typeof c.similarite_alt === 'number' && typeof c.ancre_hasard === 'number' &&
        c.similarite_alt < c.ancre_hasard
      lignes.push(['Classe CLIP', c.classe || c.preuve_manquante || 'non mesurée'],
        ['Similarité alt', mesure(c.similarite_alt) + (sousAncre ? ' (sous l’ancre de hasard)' : '')],
        ['Ancre de hasard', mesure(c.ancre_hasard)])
    }
    if (m.captcha) lignes.push(['CAPTCHA', m.captcha.raison])
    if (m.preuve_manquante) lignes.push(['Preuve manquante', m.preuve_manquante])
    lignes.push(['Indice de revue', indice(p)])
    liste(article, lignes)
    vignette(article, p, 'Image analysée, nom accessible ' + nom)
  }
  const GROUPES = [['contrast', 'Contraste', contraste], ['images', 'Images', image]]
  let courant = 0
  async function charger(id) {
    // Un chargement plus récent rend les réponses précédentes caduques : jamais deux audits mêlés.
    const n = ++courant
    out.replaceChildren()
    status.textContent = 'Chargement des preuves des plugins…'
    try {
      const response = await fetch('/review/preuves/' + id, {credentials: 'same-origin', redirect: 'error'})
      if (!response.ok) throw Error()
      const preuves = await response.json()
      if (n !== courant) return
      const contextes = new Map(preuves
        .filter((p) => p.plugin === 'images' && volet(p.mesures || {}) === 'regles')
        .map((p) => [p.empreinte_entree, p.mesures]))
      const comptes = []
      for (const [plugin, titre, rendu] of GROUPES) {
        // Les preuves « Suspect » d'abord : ce sont elles que le relecteur doit voir en premier.
        const lot = preuves.filter((p) => p.plugin === plugin).sort((a, b) => suspect(b) - suspect(a))
        if (!lot.length) continue
        const nbSuspect = lot.filter(suspect).length
        comptes.push(titre + ' : ' + lot.length + ' (dont ' + nbSuspect + ' suspectes)')
        const groupe = add(out, 'details', '')
        add(groupe, 'summary', titre + ' · ' + lot.length + ' preuves · ' + nbSuspect + ' suspectes')
        for (const p of lot) rendu(add(groupe, 'article', ''), p, contextes)
      }
      status.textContent = comptes.length
        ? 'Preuves chargées. ' + comptes.join(' · ') + '.'
        : 'Aucune preuve des plugins contraste ou images pour cet audit.'
    } catch {
      if (n !== courant) return
      status.textContent = 'Preuves des plugins indisponibles. Vérifiez l’identifiant et votre session.'
    }
  }
  audit.addEventListener('submit', () => {
    const id = document.querySelector('#audit-id').value.trim()
    if (/^[a-zA-Z0-9_-]+$/.test(id)) charger(id)
  })
})()
