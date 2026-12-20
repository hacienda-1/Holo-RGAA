//! Preuves de page structurées, sans secret ni texte libre.
//!
//! Le script `SCRIPT_PREUVE_PAGE` est évalué une seule fois dans la page après
//! son chargement. Il ne relève que des faits observables du DOM (médias,
//! formulaires, images, embeds, composants, contrôles d'usage) et retire les
//! paramètres d'URL : une preuve de page ne doit ni exposer une query string
//! ni un contenu utilisateur.

use serde::{Deserialize, Serialize};

/// Script navigateur évalué dans la page auditée. Il retourne un objet JSON
/// directement (pas une chaîne), borné en taille par des listes tronquées.
pub const SCRIPT_PREUVE_PAGE: &str = r#"
(() => {
  const taille = value => String(value == null ? '' : value).slice(0, 300);
  const urlPublique = value => {
    if (!value) return null;
    const s = String(value);
    if (s.startsWith('data:')) return 'data:';
    try {
      const u = new URL(s, location.href);
      return taille(u.origin + u.pathname);
    } catch (_) {
      return taille(s.split(/[?#]/)[0]);
    }
  };
  const selecteur = el => {
    const parts = [];
    let courant = el;
    let profondeur = 0;
    while (courant && courant.nodeType === 1 && profondeur < 6) {
      const tag = courant.tagName.toLowerCase();
      if (courant.id) {
        parts.unshift(tag + '#' + taille(courant.id).slice(0, 60));
        break;
      }
      let index = 1;
      let frere = courant.previousElementSibling;
      while (frere) {
        if (frere.tagName === courant.tagName) index++;
        frere = frere.previousElementSibling;
      }
      parts.unshift(tag + ':nth-of-type(' + index + ')');
      courant = courant.parentElement;
      profondeur++;
    }
    return parts.join('>').slice(0, 240);
  };
  const a = (el, attr) => el.hasAttribute(attr);
  const attr = (el, name) => {
    const v = el.getAttribute(name);
    return v == null ? null : taille(v);
  };
  const liste = (selector, max) => Array.from(document.querySelectorAll(selector)).slice(0, max);

  const labelsParFor = new Map();
  for (const label of Array.from(document.querySelectorAll('label[for]')).slice(0, 400)) {
    const cible = label.getAttribute('for');
    if (cible && !labelsParFor.has(cible)) {
      labelsParFor.set(cible, (label.textContent || '').slice(0, 300));
    }
  }
  const texteProche = el => {
    let morceaux = [];
    const label = el.closest('label') || (el.id ? labelsParFor.get(el.id) : null);
    if (label) morceaux.push(label.textContent || label);
    const describedBy = el.getAttribute('aria-describedby');
    if (describedBy) {
      for (const id of describedBy.split(/\s+/).slice(0, 4)) {
        const n = document.getElementById(id);
        if (n) morceaux.push(n.textContent || '');
      }
    }
    for (const nom of ['placeholder', 'title', 'aria-label']) {
      const v = el.getAttribute(nom);
      if (v) morceaux.push(v);
    }
    return morceaux.join(' ').toLowerCase().slice(0, 600);
  };
  const indiceFormat = /(format|exemple|jj\/mm|jjmmaaaa|aaaa|mm\/aaaa|mot de passe|minimum|maximum|caract[eè]re|chiffre|lettre|email|e-mail|courriel|code postal|t[ée]l[ée]phone)/i;
  const indiceTailleFichier = /(\bko\b|\bmo\b|\bgo\b|\bkb\b|\bmb\b|\bgb\b|m[ée]ga|kilo|poids|taille|format|pdf|png|jpe?g|webp|gif)/i;

  const media = liste('video, audio', 60).map(el => ({
    selecteur: selecteur(el),
    tag: el.tagName.toLowerCase(),
    src: urlPublique(el.currentSrc || el.getAttribute('src') || (el.querySelector('source[src]') || {}).getAttribute?.('src')),
    autoplay: !!(el.autoplay || a(el, 'autoplay')),
    muted: !!(el.muted || a(el, 'muted')),
    loop: a(el, 'loop'),
    controls: a(el, 'controls'),
    paused: typeof el.paused === 'boolean' ? el.paused : null,
    current_time: typeof el.currentTime === 'number' ? Math.round(el.currentTime * 100) / 100 : 0,
    duration: Number.isFinite(el.duration) ? Math.round(el.duration * 100) / 100 : null,
    video_width: el.tagName.toLowerCase() === 'video' ? (el.videoWidth || 0) : 0,
    video_height: el.tagName.toLowerCase() === 'video' ? (el.videoHeight || 0) : 0,
    captions: !!el.querySelector('track[kind="captions"], track[kind="subtitles"]'),
    source_count: el.querySelectorAll('source').length
  }));

  const champsDe = form => Array.from(form.querySelectorAll('input, select, textarea')).slice(0, 120).map(el => {
    const tag = el.tagName.toLowerCase();
    const type = (el.getAttribute('type') || tag).toLowerCase();
    const proche = texteProche(el);
    const fichier = tag === 'input' && type === 'file';
    return {
      selecteur: selecteur(el),
      tag,
      type,
      requis: a(el, 'required'),
      pattern: a(el, 'pattern'),
      placeholder: a(el, 'placeholder'),
      a_label: !!(el.closest('label') || (el.id && labelsParFor.has(el.id))),
      a_aria_label: a(el, 'aria-label'),
      a_aria_describedby: a(el, 'aria-describedby'),
      a_title: a(el, 'title'),
      a_minlength: a(el, 'minlength'),
      a_maxlength: a(el, 'maxlength'),
      a_min: a(el, 'min'),
      a_max: a(el, 'max'),
      a_step: a(el, 'step'),
      autocomplete: attr(el, 'autocomplete'),
      accept: fichier ? attr(el, 'accept') : null,
      coche: (type === 'checkbox' || type === 'radio') ? !!el.checked : null,
      desactive: !!el.disabled,
      indice_format: indiceFormat.test(proche),
      indice_limite_fichier: fichier ? indiceTailleFichier.test(proche) : false
    };
  });

  const formulaires = liste('form', 40).map(form => ({
    selecteur: selecteur(form),
    has_submit: !!form.querySelector('button[type="submit"], input[type="submit"], button:not([type])'),
    champs: champsDe(form)
  }));

  const images = liste('img', 200).map(el => {
    const r = el.getBoundingClientRect();
    const src = el.currentSrc || el.getAttribute('src') || '';
    return {
      selecteur: selecteur(el),
      src: urlPublique(src),
      svg: /\.svg(?:$|[?#])/i.test(src) || src.startsWith('data:image/svg'),
      largeur_naturelle: el.naturalWidth || 0,
      hauteur_naturelle: el.naturalHeight || 0,
      largeur_affichee: Math.round(r.width * 10) / 10,
      hauteur_affichee: Math.round(r.height * 10) / 10,
      visible: r.width > 0 && r.height > 0 && getComputedStyle(el).display !== 'none' && getComputedStyle(el).visibility !== 'hidden',
      loading: attr(el, 'loading'),
      variantes: a(el, 'srcset') || !!el.closest('picture')
    };
  });

  const embeds = liste('object, embed, applet', 40).map(el => ({
    selecteur: selecteur(el),
    tag: el.tagName.toLowerCase(),
    type: (el.getAttribute('type') || '').toLowerCase().slice(0, 120),
    url: urlPublique(el.getAttribute('data') || el.getAttribute('src'))
  }));

  const rolesNonNatifs = new Set(['button', 'checkbox', 'radio', 'switch', 'slider', 'spinbutton', 'combobox', 'listbox', 'tab', 'menuitem']);
  const natifs = new Set(['button', 'input', 'select', 'textarea', 'a']);
  const composantsNonNatifs = Array.from(document.querySelectorAll('[role]')).filter(el => {
    const role = (el.getAttribute('role') || '').toLowerCase();
    return rolesNonNatifs.has(role) && !natifs.has(el.tagName.toLowerCase());
  }).slice(0, 60).map(el => ({
    selecteur: selecteur(el),
    tag: el.tagName.toLowerCase(),
    role: (el.getAttribute('role') || '').toLowerCase().slice(0, 40),
    tabindex: attr(el, 'tabindex'),
    onclick: a(el, 'onclick') || typeof el.onclick === 'function'
  }));
  const natifsCount = document.querySelectorAll('button, input:not([type="hidden"]), select, textarea, a[href]').length;

  const preselectionnes = Array.from(document.querySelectorAll('input[type="checkbox"][checked], input[type="radio"][checked]'))
    .slice(0, 60).map(selecteur);

  const telechargements = Array.from(document.querySelectorAll('a[href]')).filter(el => {
    const href = el.getAttribute('href') || '';
    if (!href || href.startsWith('#')) return false;
    const t = urlPublique(href) || '';
    const ext = (t.split('/').pop() || '').split('.')[1] || '';
    return a(el, 'download') || /^(pdf|zip|rar|7z|docx?|xlsx?|pptx?|odt|ods|odp|txt|csv|mp4|webm|mp3|wav|ogg|mov|avi)$/i.test(ext);
  }).slice(0, 60).map(el => {
    const t = urlPublique(el.getAttribute('href'));
    const nom = (t || '').split('/').pop() || '';
    const ext = nom.includes('.') ? nom.split('.').pop().toLowerCase() : '';
    const texte = ((el.textContent || '') + ' ' + (el.parentElement?.textContent || '')).slice(0, 400);
    return {
      selecteur: selecteur(el),
      url: t,
      ext,
      indice_poids: /\b\d[\d\s.,]*\s*(ko|mo|go|kb|mb|gb|m[ée]ga|kilo)\b/i.test(texte)
    };
  });

  const motsSobriete = /(sobri|éco|eco|économie de données|economie de donnees|data saver|impact|empreinte|consommation|mode sombre|dark mode)/i;
  const controlesUsage = Array.from(document.querySelectorAll('button, a, [role="button"], input[type="button"], input[type="submit"]'))
    .filter(el => {
      const texte = ((el.getAttribute('aria-label') || '') + ' ' + (el.getAttribute('title') || '') + ' ' + (el.textContent || '')).slice(0, 300);
      return motsSobriete.test(texte);
    }).slice(0, 40).map(el => ({
      selecteur: selecteur(el),
      tag: el.tagName.toLowerCase()
    }));

  let mediaQueries = null;
  try {
    let found = false;
    let readable = false;
    for (const sheet of Array.from(document.styleSheets || [])) {
      let rules;
      try { rules = sheet.cssRules; } catch (_) { continue; }
      if (!rules) continue;
      readable = true;
      const walk = list => {
        for (const rule of Array.from(list)) {
          if (!rule) continue;
          if (rule.type === 4 || (rule.media && rule.conditionText !== undefined) || (typeof rule.cssText === 'string' && rule.cssText.trim().startsWith('@media'))) {
            found = true;
            return;
          }
          if (rule.cssRules) walk(rule.cssRules);
          if (found) return;
        }
      };
      walk(rules);
      if (found) break;
    }
    mediaQueries = readable ? found : null;
  } catch (_) { mediaQueries = null; }

  const viewportMeta = document.querySelector('meta[name="viewport"]');
  const dpr = window.devicePixelRatio || 1;
  const largeur = window.innerWidth || 0;
  const hauteur = window.innerHeight || 0;
  return {
    url: urlPublique(location.href),
    titre: document.title ? String(document.title).slice(0, 300) : null,
    lang: document.documentElement.getAttribute('lang') || null,
    doctype: document.doctype ? document.doctype.name : null,
    viewport_meta: viewportMeta ? taille(viewportMeta.getAttribute('content') || '') : null,
    viewport_largeur: largeur,
    viewport_hauteur: hauteur,
    dpr,
    debordement_horizontal: document.documentElement.scrollWidth > largeur + 1,
    media_queries: mediaQueries,
    media,
    formulaires,
    images,
    svg_inline: document.querySelectorAll('svg').length,
    embeds,
    composants_non_natifs: composantsNonNatifs,
    elements_natifs: natifsCount,
    preselectionnes,
    telechargements,
    controles_usage: controlesUsage
  };
})()
"#;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PageEvidence {
    pub url: Option<String>,
    pub titre: Option<String>,
    pub lang: Option<String>,
    pub doctype: Option<String>,
    pub viewport_meta: Option<String>,
    pub viewport_largeur: u32,
    pub viewport_hauteur: u32,
    pub dpr: f64,
    pub debordement_horizontal: bool,
    pub media_queries: Option<bool>,
    pub media: Vec<MediaEvidence>,
    pub formulaires: Vec<FormulaireEvidence>,
    pub images: Vec<ImageEvidence>,
    pub svg_inline: usize,
    pub embeds: Vec<EmbedEvidence>,
    pub composants_non_natifs: Vec<ComposantEvidence>,
    pub elements_natifs: usize,
    pub preselectionnes: Vec<String>,
    pub telechargements: Vec<TelechargementEvidence>,
    pub controles_usage: Vec<ControleUsageEvidence>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MediaEvidence {
    pub selecteur: String,
    pub tag: String,
    pub src: Option<String>,
    pub autoplay: bool,
    pub muted: bool,
    pub loop_: bool,
    pub controls: bool,
    pub paused: Option<bool>,
    pub current_time: f64,
    pub duration: Option<f64>,
    pub video_width: u32,
    pub video_height: u32,
    pub captions: bool,
    pub source_count: usize,
}

// `loop` est un mot-clé Rust : le champ JSON garde le nom d'attribut HTML.
impl MediaEvidence {
    pub fn en_boucle(&self) -> bool {
        self.loop_
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FormulaireEvidence {
    pub selecteur: String,
    pub has_submit: bool,
    pub champs: Vec<ChampEvidence>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ChampEvidence {
    pub selecteur: String,
    pub tag: String,
    #[serde(rename = "type")]
    pub type_champ: String,
    pub requis: bool,
    pub pattern: bool,
    pub placeholder: bool,
    pub a_label: bool,
    pub a_aria_label: bool,
    pub a_aria_describedby: bool,
    pub a_title: bool,
    pub a_minlength: bool,
    pub a_maxlength: bool,
    pub a_min: bool,
    pub a_max: bool,
    pub a_step: bool,
    pub autocomplete: Option<String>,
    pub accept: Option<String>,
    pub coche: Option<bool>,
    pub desactive: bool,
    pub indice_format: bool,
    pub indice_limite_fichier: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ImageEvidence {
    pub selecteur: String,
    pub src: Option<String>,
    pub svg: bool,
    pub largeur_naturelle: u32,
    pub hauteur_naturelle: u32,
    pub largeur_affichee: f64,
    pub hauteur_affichee: f64,
    pub visible: bool,
    pub loading: Option<String>,
    pub variantes: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct EmbedEvidence {
    pub selecteur: String,
    pub tag: String,
    #[serde(rename = "type")]
    pub type_embed: String,
    pub url: Option<String>,
}

impl EmbedEvidence {
    /// Technologies propriétaires manifestes (greffons historiques) : un fait à
    /// examiner pour 1.9, jamais une preuve d'interopérabilité à elle seule.
    pub fn proprietaire(&self) -> bool {
        self.tag == "applet"
            || self.type_embed.contains("shockwave-flash")
            || self.type_embed.contains("x-shockwave")
            || self.type_embed.contains("silverlight")
            || self.type_embed.contains("java-")
            || self.type_embed.contains("x-java")
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ComposantEvidence {
    pub selecteur: String,
    pub tag: String,
    pub role: String,
    pub tabindex: Option<String>,
    pub onclick: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TelechargementEvidence {
    pub selecteur: String,
    pub url: Option<String>,
    pub ext: String,
    pub indice_poids: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ControleUsageEvidence {
    pub selecteur: String,
    pub tag: String,
}

impl PageEvidence {
    /// Lit la sortie du script de preuve. Refuse autre chose qu'un objet JSON
    /// ou une chaîne contenant cet objet.
    pub fn depuis_json(valeur: &serde_json::Value) -> Result<Self, String> {
        let mut evidence: Self = match valeur {
            serde_json::Value::String(texte) => {
                serde_json::from_str(texte).map_err(|e| format!("preuve de page invalide : {e}"))?
            }
            _ => serde_json::from_value(valeur.clone())
                .map_err(|e| format!("preuve de page invalide : {e}"))?,
        };
        evidence.nettoyer();
        Ok(evidence)
    }

    /// Retire toute query/fragment des URL conservées et borne les listes.
    pub fn nettoyer(&mut self) {
        // The title is page-owned text; never persist it in evidence artifacts.
        self.titre = None;
        if let Some(url) = &mut self.url {
            *url = crate::checks::url_publique(url);
        }
        self.media.truncate(60);
        for m in &mut self.media {
            if let Some(src) = &mut m.src {
                *src = crate::checks::url_publique(src);
            }
            m.selecteur = m.selecteur.chars().take(240).collect();
        }
        self.formulaires.truncate(40);
        for f in &mut self.formulaires {
            f.champs.truncate(120);
            for c in &mut f.champs {
                c.selecteur = c.selecteur.chars().take(240).collect();
            }
        }
        self.images.truncate(200);
        for i in &mut self.images {
            if let Some(src) = &mut i.src {
                *src = crate::checks::url_publique(src);
            }
        }
        self.embeds.truncate(40);
        for e in &mut self.embeds {
            if let Some(url) = &mut e.url {
                *url = crate::checks::url_publique(url);
            }
        }
        self.composants_non_natifs.truncate(60);
        self.preselectionnes.truncate(60);
        self.telechargements.truncate(60);
        for t in &mut self.telechargements {
            if let Some(url) = &mut t.url {
                *url = crate::checks::url_publique(url);
            }
        }
        self.controles_usage.truncate(40);
    }

    /// Tous les champs de formulaires de la page.
    pub fn champs(&self) -> impl Iterator<Item = &ChampEvidence> {
        self.formulaires.iter().flat_map(|f| f.champs.iter())
    }

    /// Médias effectivement en lecture au moment de l'observation.
    pub fn media_en_lecture(&self) -> impl Iterator<Item = &MediaEvidence> {
        self.media
            .iter()
            .filter(|m| m.autoplay || m.paused == Some(false))
    }

    /// Vrai si la preuve de page est structurellement vide (script non exécuté).
    pub fn est_vide(&self) -> bool {
        self.url.is_none()
            && self.titre.is_none()
            && self.media.is_empty()
            && self.formulaires.is_empty()
            && self.images.is_empty()
            && self.embeds.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn le_script_de_preuve_borne_et_ne_lit_pas_les_valeurs_saisies() {
        assert!(SCRIPT_PREUVE_PAGE.contains("urlPublique"));
        assert!(SCRIPT_PREUVE_PAGE.contains("slice(0, 300)"));
        assert!(!SCRIPT_PREUVE_PAGE.contains(".value"));
        assert!(!SCRIPT_PREUVE_PAGE.contains("innerHTML"));
        assert!(!SCRIPT_PREUVE_PAGE.contains("querySelector('label[for="));
    }

    #[test]
    fn la_preuve_est_relue_et_nettoyee() {
        let brut = serde_json::json!({
            "url": "https://exemple.test/page?token=secret#frag",
            "titre": "Titre",
            "viewport_largeur": 1280,
            "media": [{
                "selecteur": "video:nth-of-type(1)",
                "tag": "video",
                "src": "https://exemple.test/v.mp4?token=secret",
                "autoplay": true,
                "paused": false,
                "video_width": 1920,
                "video_height": 1080
            }],
            "telechargements": [{
                "selecteur": "a:nth-of-type(1)",
                "url": "https://exemple.test/doc.pdf?x=1",
                "ext": "pdf",
                "indice_poids": false
            }]
        });
        let evidence = PageEvidence::depuis_json(&brut).expect("preuve valide");
        assert_eq!(evidence.url.as_deref(), Some("https://exemple.test/page"));
        assert_eq!(
            evidence.media[0].src.as_deref(),
            Some("https://exemple.test/v.mp4")
        );
        assert_eq!(
            evidence.telechargements[0].url.as_deref(),
            Some("https://exemple.test/doc.pdf")
        );
        assert_eq!(evidence.titre, None);
        assert_eq!(evidence.media_en_lecture().count(), 1);
        assert!(!serde_json::to_string(&evidence).unwrap().contains("secret"));
    }

    #[test]
    fn un_embed_proprietaire_est_reconnu() {
        let flash = EmbedEvidence {
            tag: "embed".into(),
            type_embed: "application/x-shockwave-flash".into(),
            ..Default::default()
        };
        assert!(flash.proprietaire());
        let pdf = EmbedEvidence {
            tag: "embed".into(),
            type_embed: "application/pdf".into(),
            ..Default::default()
        };
        assert!(!pdf.proprietaire());
    }
}
