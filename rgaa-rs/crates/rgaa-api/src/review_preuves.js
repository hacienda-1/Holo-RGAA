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
  function image(article, p) {
    const m = p.mesures || {}
    const ocr = m.ocr || {}
    const clip = m.clip || {}
    add(article, 'h3', 'PreuveImage · ' + sujet(p))
    const nom = m.nom_accessible ? '« ' + m.nom_accessible + ' »' : 'absent'
    const sousAncre = typeof clip.similarite_alt === 'number' && typeof clip.ancre_hasard === 'number' &&
      clip.similarite_alt < clip.ancre_hasard
    const lignes = [
      ['Tests', p.tests.join(', ')],
      ['Portée', portee(p)],
      ['Nœud', String(m.type_noeud ?? 'inconnu')],
      ['Nom accessible', nom + (m.dans_lien ? ' (dans un lien)' : '')],
      ['Occurrences sur le site', String(m.occurrences_site ?? 0)],
      ['Règles', (m.regles || []).join(', ') || 'aucune'],
      ['Texte OCR', ocr.texte || ocr.preuve_manquante || 'aucun'],
      ['Couverture OCR', mesure(ocr.couverture)],
      ['Confiance OCR', mesure(ocr.confiance)],
      ['Classe CLIP', clip.classe || clip.preuve_manquante || 'non mesurée'],
      ['Similarité alt', mesure(clip.similarite_alt) + (sousAncre ? ' (sous l’ancre de hasard)' : '')],
      ['Ancre de hasard', mesure(clip.ancre_hasard)],
      ['Indice de revue', indice(p)],
    ]
    if (m.captcha) lignes.push(['CAPTCHA', m.captcha.raison])
    if (m.preuve_manquante) lignes.push(['Preuve manquante', m.preuve_manquante])
    liste(article, lignes)
    vignette(article, p, 'Image analysée, nom accessible ' + nom)
  }
  const GROUPES = [['contrast', 'Contraste', contraste], ['images', 'Images', image]]
  async function charger(id) {
    out.replaceChildren()
    status.textContent = 'Chargement des preuves des plugins…'
    try {
      const response = await fetch('/review/preuves/' + id, {credentials: 'same-origin', redirect: 'error'})
      if (!response.ok) throw Error()
      const preuves = await response.json()
      const comptes = []
      for (const [plugin, titre, rendu] of GROUPES) {
        // Les preuves « Suspect » d'abord : ce sont elles que le relecteur doit voir en premier.
        const lot = preuves.filter((p) => p.plugin === plugin).sort((a, b) => suspect(b) - suspect(a))
        if (!lot.length) continue
        const nbSuspect = lot.filter(suspect).length
        comptes.push(titre + ' : ' + lot.length + ' (dont ' + nbSuspect + ' suspectes)')
        const groupe = add(out, 'details', '')
        add(groupe, 'summary', titre + ' · ' + lot.length + ' preuves · ' + nbSuspect + ' suspectes')
        for (const p of lot) rendu(add(groupe, 'article', ''), p)
      }
      status.textContent = comptes.length
        ? 'Preuves chargées. ' + comptes.join(' · ') + '.'
        : 'Aucune preuve des plugins contraste ou images pour cet audit.'
    } catch {
      status.textContent = 'Preuves des plugins indisponibles. Vérifiez l’identifiant et votre session.'
    }
  }
  audit.addEventListener('submit', () => {
    const id = document.querySelector('#audit-id').value.trim()
    if (/^[a-zA-Z0-9_-]+$/.test(id)) charger(id)
  })
})()
