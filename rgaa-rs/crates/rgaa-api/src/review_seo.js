(() => {
  const audit = document.querySelector('#audit')
  const queue = document.querySelector('#queue')
  const pending = document.querySelector('#pending')
  const add = (parent, tag, text) => {
    const element = document.createElement(tag)
    element.textContent = text
    parent.append(element)
    return element
  }
  function pdfControls(url) {
    const panel = add(queue,'section','')
    add(panel,'h3','Rapport client')
    const preview = add(panel,'button','Préparer le PDF pour relecture')
    const status = add(panel,'p','')
    status.setAttribute('role','status')
    const actions = add(panel,'div','')
    const download = (data,name) => {
      const a = document.createElement('a')
      a.href = URL.createObjectURL(data)
      a.download = name
      a.click()
      setTimeout(()=>URL.revokeObjectURL(a.href),60000)
    }
    preview.onclick = async () => {
      actions.replaceChildren()
      preview.disabled = true
      status.textContent = 'Préparation du rapport…'
      try {
        const pdf = await fetch(url+'/pdf',{method:'POST',redirect:'error'})
        if (!pdf.ok) { status.textContent = await pdf.text() || 'Rapport indisponible.'; return }
        const hash = pdf.headers.get('x-pdf-hash')
        const file = pdf.headers.get('x-pdf-name')
        const bytes = await pdf.blob()
        if (!hash || !file || bytes.type!=='application/pdf') throw Error()
        status.textContent = 'Points « à revoir » non relus et exclus : '+pdf.headers.get('x-unreviewed')+'.'
        add(actions,'p','Empreinte du PDF : '+hash)
        const read = add(actions,'button','Télécharger le PDF à relire')
        const approve = add(actions,'button','Approuver ce PDF pour un seul envoi')
        approve.disabled = true
        read.onclick = () => { download(bytes,file); approve.disabled = false }
        approve.onclick = async () => {
          approve.disabled = true
          preview.disabled = true
          try {
            const result = await fetch(url+'/approve',{method:'POST',redirect:'error',headers:{'Content-Type':'application/json'},body:JSON.stringify(hash)})
            if (!result.ok) {status.textContent = await result.text() || 'Approbation refusée.'; return}
            download(await result.blob(),file+'.json')
            status.textContent = 'Approbation téléchargée. Aucun envoi effectué.'
          } catch {status.textContent = 'Approbation non confirmée. Préparez un nouvel aperçu.'}
          finally {preview.disabled = false}
        }
      } catch {status.textContent = 'Rapport indisponible. Vérifiez votre session.'}
      finally {preview.disabled = false}
    }
  }
  async function load(url, notice = '') {
    audit.querySelector('button').disabled = true
    queue.replaceChildren()
    pending.textContent = 'Chargement des preuves…'
    try {
      const response = await fetch(url, {redirect:'error'})
      if (!response.ok) throw Error()
      const groupes = new Map()
      const nonLus = new Set()
      for (const [id, p] of Object.entries(await response.json())) {
        if (p.verdict === 'a_revoir' && !p.reprise) nonLus.add(JSON.stringify([p.controle,p.page]))
        if (!groupes.has(p.controle)) groupes.set(p.controle, new Map())
        const pages = groupes.get(p.controle)
        if (!pages.has(p.page)) pages.set(p.page, [])
        pages.get(p.page).push({id,...p})
      }
      pending.textContent = notice + (groupes.size
        ? 'Points « à revoir » non relus : ' + nonLus.size
        : 'Aucune preuve SEO complète et versionnée à relire. Vérifiez la collecte et la version des contrôles.')
      for (const [controle,pages] of groupes) {
        const groupe = add(queue,'details','')
        const titre = pages.values().next().value[0].titre
        add(groupe,'summary',controle+' · '+titre+' · pages : '+pages.size)
        const lot = add(groupe,'form','')
        const choix = new Map()
        for (const [page, points] of pages) {
          const section = add(lot,'fieldset','')
          const label = add(add(section,'legend',''),'label','')
          const box = add(label,'input','')
          box.type = 'checkbox'
          label.append(' '+page)
          choix.set(box,points)
          for (const p of points) {
            add(section,'strong',p.verdict==='non_conforme'?'Non conforme':'À revoir')
            add(section,'pre',JSON.stringify(p.valeurs,null,2))
            if (p.reprise) {
              const [geste,auteur,date] = p.reprise
              add(section,'p',(geste==='retenir'?'Retenu':'Écarté')+' par '+auteur+' le '+new Date(date).toLocaleString('fr-FR'))
            }
          }
        }
        const motif = add(add(lot,'label','Motif obligatoire pour écarter un point non conforme'),'textarea','')
        add(lot,'button','Retenir les pages cochées').value = 'retenir'
        add(lot,'button','Écarter les pages cochées').value = 'ecarter'
        const erreur = add(lot,'p','')
        erreur.setAttribute('role','alert')
        lot.onsubmit = async event => {
          event.preventDefault()
          const geste = event.submitter.value
          const selection = [...choix].filter(([box])=>box.checked).flatMap(([,points])=>points)
          if (!selection.length) { erreur.textContent = 'Cochez au moins une page.'; return }
          if (geste === 'ecarter' && !motif.value.trim() && selection.some(p=>p.verdict==='non_conforme')) {
            erreur.textContent = 'Précisez le motif pour écarter une non-conformité.'
            motif.focus()
            return
          }
          queue.inert = true
          audit.querySelector('button').disabled = true
          try {
            const result = await fetch(url,{method:'POST',redirect:'error',headers:{'Content-Type':'application/json'},
              body:JSON.stringify({geste,preuves:selection.map(p=>p.id),motif:motif.value})})
            if (!result.ok) throw Error()
            await load(url,'Décision enregistrée. ')
            pending.focus()
          } catch {
            erreur.textContent = 'Enregistrement non confirmé. Vérifiez votre session puis rechargez les preuves.'
          } finally {
            queue.inert = false
            audit.querySelector('button').disabled = false
          }
        }
      }
      if (groupes.size) pdfControls(url)
    } catch {
      pending.textContent = 'Impossible de charger cet audit. Vérifiez son identifiant et votre session.'
    } finally {
      audit.querySelector('button').disabled = false
    }
  }
  pending.tabIndex = -1
  audit.onsubmit = event => {
    event.preventDefault()
    const id = document.querySelector('#audit-id').value.trim()
    if (!/^[a-zA-Z0-9_-]+$/.test(id)) { pending.textContent = 'Identifiant invalide.'; return }
    load('/review/seo/'+id)
  }
})()
