use ratatui::crossterm::event::{self, Event, KeyCode, KeyEventKind};
use ratatui::layout::{Alignment, Constraint, Direction, Layout};
use ratatui::prelude::Stylize;
use ratatui::style::Color;
use ratatui::text::{Line, Text};
use ratatui::widgets::{Block, Borders, Paragraph, Row, Table, TableState};
use ratatui::Frame;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

#[derive(Debug, Clone)]
pub enum AuditStep {
    UrlInput,
    Running {
        phase: String,
        progress: f32,
    },
    ResultsSummary {
        audit: rgaa_core::AuditResult,
    },
    DrillDown {
        audit: rgaa_core::AuditResult,
        criterion_id: String,
    },
    Error(String),
}

#[derive(Debug)]
pub struct AuditWizard {
    pub step: AuditStep,
    pub url: String,
    pub domains: Vec<rgaa_core::AuditDomain>,
    pub audit_type: rgaa_core::AuditType,
    pub table_state: TableState,
    pub pending: Option<PendingAudit>,
}

#[derive(Debug)]
pub struct PendingAudit {
    pub rx: mpsc::Receiver<rgaa_orchestrator::AuditEvent>,
    pub phases: Vec<rgaa_orchestrator::AuditPhase>,
    pub done: Option<Result<rgaa_core::AuditResult, String>>,
}

impl Default for AuditWizard {
    fn default() -> Self {
        Self {
            step: AuditStep::UrlInput,
            url: String::new(),
            domains: vec![rgaa_core::AuditDomain::A11y],
            audit_type: rgaa_core::AuditType::default(),
            table_state: TableState::default(),
            pending: None,
        }
    }
}

/// Tick between redraws while the wizard waits for input. Short enough that
/// audit progress reads as live, long enough not to spin the CPU.
const TICK: Duration = Duration::from_millis(100);

pub fn run_audit_wizard() -> std::io::Result<()> {
    // `try_init` enables raw mode and enters the alternate screen before it
    // can still fail; on that path the restore below is never reached.
    let mut terminal = ratatui::try_init().inspect_err(|_| ratatui::restore())?;
    let result = audit_loop(&mut terminal);
    // Restore either way: a terminal left in raw mode is worse than the error
    // that caused it.
    ratatui::restore();
    result
}

/// Polls for input on a tick so orchestrator progress repaints without a
/// keypress. Terminal I/O errors are returned; the caller restores.
fn audit_loop(terminal: &mut ratatui::DefaultTerminal) -> std::io::Result<()> {
    let mut wizard = AuditWizard::default();
    let mut input_buffer = String::new();
    terminal.clear()?;

    loop {
        terminal.draw(|frame| render_audit(&mut wizard, frame, &input_buffer))?;

        // Poll instead of blocking on `event::read`: the audit runs on its own
        // thread, so the progress screen has to repaint — and reach
        // `ResultsSummary` — without the user touching the keyboard.
        if event::poll(TICK)? {
            if let Event::Key(key) = event::read()? {
                // Windows reports press *and* release; only act on the press.
                if key.kind != KeyEventKind::Press {
                    continue;
                }
                match &wizard.step {
                    AuditStep::UrlInput => match key.code {
                        KeyCode::Enter => {
                            if !input_buffer.is_empty() {
                                wizard.url = input_buffer.clone();
                                input_buffer.clear();

                                let (tx, rx) = mpsc::channel();
                                let url = wizard.url.clone();
                                let domains = wizard.domains.clone();
                                let audit_type = wizard.audit_type;
                                let tx_done = tx.clone();
                                thread::spawn(move || {
                                    run_audit_thread(url, domains, audit_type, tx, tx_done)
                                });

                                wizard.pending = Some(PendingAudit {
                                    rx,
                                    phases: Vec::new(),
                                    done: None,
                                });
                                wizard.step = AuditStep::Running {
                                    phase: "Starting audit...".to_string(),
                                    progress: 0.0,
                                };
                            }
                        }
                        KeyCode::Char(c) => {
                            input_buffer.push(c);
                        }
                        KeyCode::Tab => cycle_domains(&mut wizard.domains),
                        KeyCode::BackTab => wizard.audit_type = next_audit_type(wizard.audit_type),
                        KeyCode::Backspace => {
                            input_buffer.pop();
                        }
                        KeyCode::Esc => {
                            break;
                        }
                        _ => {}
                    },
                    AuditStep::Running { .. } => {
                        if key.code == KeyCode::Char('q') {
                            break;
                        }
                    }
                    AuditStep::ResultsSummary { .. } => match key.code {
                        KeyCode::Char('q') | KeyCode::Esc => {
                            break;
                        }
                        KeyCode::Down => {
                            let max = visible_result_count(&wizard.step);
                            let new_idx = (wizard.table_state.selected().unwrap_or(0) + 1)
                                .min(max.saturating_sub(1));
                            wizard.table_state.select(Some(new_idx));
                        }
                        KeyCode::Up => {
                            let new_idx =
                                wizard.table_state.selected().unwrap_or(0).saturating_sub(1);
                            wizard.table_state.select(Some(new_idx));
                        }
                        KeyCode::Enter => {
                            // Drill into the row the table actually shows — an
                            // audited criterion, not the n-th catalog entry.
                            if let AuditStep::ResultsSummary { audit } = &wizard.step {
                                let selected = wizard
                                    .table_state
                                    .selected()
                                    .and_then(|idx| visible_criteria(audit).get(idx).copied())
                                    .map(|r| r.criterion_id.clone());
                                if let Some(criterion_id) = selected {
                                    wizard.step = AuditStep::DrillDown {
                                        audit: audit.clone(),
                                        criterion_id,
                                    };
                                }
                            }
                        }
                        _ => {}
                    },
                    AuditStep::DrillDown { .. } => {
                        if key.code == KeyCode::Esc || key.code == KeyCode::Char('q') {
                            if let AuditStep::DrillDown { audit, .. } = &wizard.step {
                                wizard.step = AuditStep::ResultsSummary {
                                    audit: audit.clone(),
                                };
                            }
                        }
                    }
                    AuditStep::Error(_) => {
                        if key.code == KeyCode::Enter || key.code == KeyCode::Esc {
                            break;
                        }
                    }
                }
            }
        }

        // Drain events from the audit task
        if let Some(pending) = wizard.pending.as_mut() {
            loop {
                match pending.rx.try_recv() {
                    Ok(rgaa_orchestrator::AuditEvent::Phase(phase)) => {
                        pending.phases.push(phase);
                        wizard.step = AuditStep::Running {
                            phase: phase.label().to_string(),
                            progress: phase.progress(),
                        };
                    }
                    Ok(rgaa_orchestrator::AuditEvent::Done(result)) => {
                        pending.done = Some(*result);
                        break;
                    }
                    Err(std::sync::mpsc::TryRecvError::Empty) => break,
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                        pending.done = Some(Err(
                            "audit task ended without returning a result".to_string()
                        ));
                        break;
                    }
                }
            }

            if let Some(done) = pending.done.take() {
                match done {
                    Ok(audit) => {
                        wizard.table_state.select(Some(0));
                        wizard.step = AuditStep::ResultsSummary { audit };
                    }
                    Err(e) => {
                        wizard.step = AuditStep::Error(e);
                    }
                }
                wizard.pending = None;
            }
        }
    }

    Ok(())
}

/// Number of rows the results table renders, which bounds the selection.
fn visible_result_count(step: &AuditStep) -> usize {
    match step {
        AuditStep::ResultsSummary { audit } | AuditStep::DrillDown { audit, .. } => {
            let criteria = visible_criteria(audit).len();
            if criteria == 0 {
                audit.domain_observations.len()
            } else {
                criteria
            }
        }
        _ => 0,
    }
}

fn visible_criteria(audit: &rgaa_core::AuditResult) -> Vec<&rgaa_core::CriterionResult> {
    let mut rows: Vec<_> = audit
        .pages
        .first()
        .into_iter()
        .flat_map(|page| &page.criteria)
        .collect();
    for site in &audit.site_criteria {
        if !rows.iter().any(|row| row.criterion_id == site.criterion_id) {
            rows.push(site);
        }
    }
    rows
}

/// Body of the worker thread that runs one audit.
///
/// The wizard owns the terminal on the calling thread, so the audit gets a
/// runtime of its own and reports back over `tx`. The work itself goes
/// through the same [`rgaa_orchestrator::Orchestrator`] the headless
/// `rgaa audit` path uses — the TUI adds no second pipeline.
fn run_audit_thread(
    url: String,
    domains: Vec<rgaa_core::AuditDomain>,
    audit_type: rgaa_core::AuditType,
    tx: mpsc::Sender<rgaa_orchestrator::AuditEvent>,
    tx_done: mpsc::Sender<rgaa_orchestrator::AuditEvent>,
) {
    let rt = match tokio::runtime::Runtime::new() {
        Ok(rt) => rt,
        Err(e) => {
            let _ = tx_done.send(rgaa_orchestrator::AuditEvent::Done(Box::new(Err(format!(
                "failed to start the audit runtime: {e}"
            )))));
            return;
        }
    };

    rt.block_on(async move {
        // The wizard is the other advertised audit entry point; gate it with
        // the same licence check as `rgaa audit` (#87).
        let gate = rgaa_cli::license::gate_from_env();
        if let Err(e) =
            rgaa_cli::license::admit(&gate, rgaa_license::Feature::FullAudit, chrono::Utc::now())
        {
            let _ = tx_done.send(rgaa_orchestrator::AuditEvent::Done(Box::new(Err(
                e.to_string()
            ))));
            return;
        }

        let orchestrator = rgaa_orchestrator::Orchestrator::new();
        let config = rgaa_core::CrawlConfig {
            domains,
            audit_type,
            ..rgaa_core::CrawlConfig::default()
        };
        let result = orchestrator
            .run_with_progress(&url, &config, move |phase| {
                let _ = tx.send(rgaa_orchestrator::AuditEvent::Phase(phase));
            })
            .await;

        if let Ok(audit) = &result {
            crate::storage::record_audit(audit).await;
        }

        let _ = tx_done.send(rgaa_orchestrator::AuditEvent::Done(Box::new(result)));
    });
}

fn cycle_domains(domains: &mut Vec<rgaa_core::AuditDomain>) {
    use rgaa_core::AuditDomain::{A11y, Seo};
    *domains = match domains.as_slice() {
        [A11y] => vec![A11y, Seo],
        [A11y, Seo] => vec![Seo],
        _ => vec![A11y],
    };
}

/// Rapide -> complémentaire -> complet -> rapide.
fn next_audit_type(current: rgaa_core::AuditType) -> rgaa_core::AuditType {
    let all = rgaa_core::AuditType::ALL;
    let idx = all.iter().position(|t| *t == current).unwrap_or(0);
    all[(idx + 1) % all.len()]
}

/// Type line and, for a partial audit, the mandatory notice. Empty when no RGAA
/// criterion was evaluated (domain-only run): the scope would claim otherwise.
fn scope_lines(audit_type: rgaa_core::AuditType, total_criteria: usize) -> Vec<String> {
    if total_criteria == 0 {
        return Vec::new();
    }
    let mut lines = vec![format!(
        "Type: {} ({} critères)",
        audit_type.label(),
        audit_type.count()
    )];
    lines.extend(audit_type.partial_notice().map(|n| format!("Mention: {n}")));
    lines
}

fn domains_label(domains: &[rgaa_core::AuditDomain]) -> &'static str {
    use rgaa_core::AuditDomain::{A11y, Seo};
    match domains {
        [A11y] => "a11y",
        [Seo] => "seo",
        [A11y, Seo] => "a11y + seo",
        _ => "a11y",
    }
}

fn audit_domain_title(domain: rgaa_core::AuditDomain) -> &'static str {
    match domain {
        rgaa_core::AuditDomain::A11y => "Accessibilité",
        rgaa_core::AuditDomain::Seo => "SEO / AEO",
        rgaa_core::AuditDomain::Securite => "Sécurité",
        rgaa_core::AuditDomain::Delivrabilite => "Délivrabilité",
        rgaa_core::AuditDomain::Obsolescence => "Obsolescence",
        rgaa_core::AuditDomain::Traceurs => "Traceurs",
        rgaa_core::AuditDomain::AssistantsIa => "Assistants IA",
        rgaa_core::AuditDomain::Performance => "Performance",
        rgaa_core::AuditDomain::Rgesn => "RGESN",
        rgaa_core::AuditDomain::Contenu => "Contenu",
    }
}

/// Two short rows per domain (≤ 80 columns): evaluated counts, then the unevaluated ones.
fn domain_count_lines(observations: &[rgaa_core::DomainObservation]) -> Vec<String> {
    use rgaa_core::{AuditDomain as D, DomainObservationState as S};
    let mut lines = Vec::new();
    for domain in [
        D::A11y,
        D::Seo,
        D::Securite,
        D::Delivrabilite,
        D::Obsolescence,
        D::Traceurs,
        D::AssistantsIa,
        D::Performance,
        D::Rgesn,
        D::Contenu,
    ] {
        let count = |state| {
            observations
                .iter()
                .filter(|o| o.domain == domain && o.state == state)
                .count()
        };
        if !observations.iter().any(|o| o.domain == domain) {
            continue;
        }
        lines.push(format!(
            "{}: observed {} | issue {}",
            audit_domain_title(domain),
            count(S::Observed),
            count(S::Issue)
        ));
        lines.push(format!(
            "  needs_review {} (non évalué) | unknown {} (non évalué)",
            count(S::NeedsReview),
            count(S::Unknown)
        ));
    }
    lines
}

fn observation_state_label(state: rgaa_core::DomainObservationState) -> &'static str {
    match state {
        rgaa_core::DomainObservationState::NeedsReview
        | rgaa_core::DomainObservationState::Unknown => "non évalué",
        _ => state.as_str(),
    }
}

fn status_color(status: &rgaa_core::CriterionStatus) -> Color {
    match status {
        rgaa_core::CriterionStatus::Pass => Color::Green,
        rgaa_core::CriterionStatus::Fail => Color::Red,
        rgaa_core::CriterionStatus::NotTested => Color::DarkGray,
        rgaa_core::CriterionStatus::NeedsReview => Color::Yellow,
        rgaa_core::CriterionStatus::NotApplicable => Color::Blue,
        rgaa_core::CriterionStatus::Error => Color::Red,
    }
}

fn status_label(status: &rgaa_core::CriterionStatus) -> &'static str {
    match status {
        rgaa_core::CriterionStatus::Pass => "PASS",
        rgaa_core::CriterionStatus::Fail => "FAIL",
        rgaa_core::CriterionStatus::NotTested => "N/A",
        rgaa_core::CriterionStatus::NeedsReview => "REVIEW",
        rgaa_core::CriterionStatus::NotApplicable => "N/A",
        rgaa_core::CriterionStatus::Error => "ERROR",
    }
}

fn render_audit(wizard: &mut AuditWizard, frame: &mut Frame, input: &str) {
    // Split the borrow up front: the results table needs the step to read
    // from and the table state to render into, at the same time.
    let AuditWizard {
        step,
        table_state,
        domains,
        audit_type,
        ..
    } = wizard;
    let area = frame.area();
    // URL + score + passed/failed, then the domain counts: the summary needs its rows.
    let summary_height = match &*step {
        AuditStep::ResultsSummary { audit } => {
            3 + scope_lines(audit.audit_type, audit.total_criteria).len() as u16
                + domain_count_lines(&audit.domain_observations).len() as u16
        }
        _ => 0,
    };
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            if summary_height > 0 {
                Constraint::Min(summary_height)
            } else {
                Constraint::Fill(1)
            },
            Constraint::Length(6),
            Constraint::Fill(1),
        ])
        .split(area);

    frame.render_widget(
        Paragraph::new("rgaa audit")
            .alignment(Alignment::Center)
            .fg(Color::Cyan),
        chunks[0],
    );

    match &*step {
        AuditStep::UrlInput => {
            let display = if input.is_empty() {
                "https://example.com".to_string()
            } else {
                input.to_string()
            };
            let lines = vec![
                Line::from("Enter target URL:"),
                Line::from(format!("> {}", display)),
                Line::from(format!("Domain: {} (Tab to cycle)", domains_label(domains))),
                Line::from(format!(
                    "Type: {} ({} critères) (Shift+Tab to cycle)",
                    audit_type.label(),
                    audit_type.count()
                )),
            ];
            frame.render_widget(
                Block::default()
                    .title("URL")
                    .borders(Borders::ALL)
                    .border_style(Color::Yellow),
                chunks[1],
            );
            let inner = Layout::default()
                .constraints([Constraint::Fill(1)])
                .split(chunks[1])[0];
            frame.render_widget(Paragraph::new(Text::from(lines)), inner);
        }
        AuditStep::Running { phase, progress } => {
            let pct = (*progress * 100.0) as u16;
            frame.render_widget(
                Block::default()
                    .title("Running Audit")
                    .borders(Borders::ALL)
                    .border_style(Color::Yellow),
                chunks[1],
            );
            let inner = Layout::default()
                .constraints([Constraint::Fill(1)])
                .split(chunks[1])[0];
            frame.render_widget(
                Paragraph::new(format!("{}\n{:.0}%", phase, pct)).alignment(Alignment::Center),
                inner,
            );
        }
        AuditStep::ResultsSummary { audit } => {
            let taux = audit.taux_global;
            let has_rgaa_results = audit.total_criteria > 0;
            let label = if !has_rgaa_results {
                "Observations de domaine"
            } else if taux >= 80.0 {
                "Conforme"
            } else if taux >= 50.0 {
                "Partiellement conforme"
            } else {
                "Non conforme"
            };
            let color = if !has_rgaa_results {
                Color::Cyan
            } else if taux >= 80.0 {
                Color::Green
            } else if taux >= 50.0 {
                Color::Yellow
            } else {
                Color::Red
            };
            let mut lines = vec![Line::from(format!("URL: {}", audit.url))];
            lines.extend(
                scope_lines(audit.audit_type, audit.total_criteria)
                    .into_iter()
                    .map(Line::from),
            );
            if has_rgaa_results {
                // A partial audit never states a conformity level.
                lines.push(Line::from(if audit.audit_type.partial_notice().is_some() {
                    format!("Score: {taux:.1}%")
                } else {
                    format!("Score: {taux:.1}% ({label})")
                }));
                lines.push(Line::from(format!(
                    "Passed: {} | Failed: {} | N/A: {}",
                    audit.passed, audit.failed, audit.na
                )));
            } else {
                lines.push(Line::from(label));
            }
            lines.extend(
                domain_count_lines(&audit.domain_observations)
                    .into_iter()
                    .map(Line::from),
            );
            frame.render_widget(Paragraph::new(Text::from(lines)).fg(color), chunks[0]);

            if !audit.pages.is_empty() || !audit.site_criteria.is_empty() {
                let criteria = rgaa_core::RgaaCriteria::all();
                let rows: Vec<Row> = visible_criteria(audit)
                    .iter()
                    .map(|result| {
                        let criterion = criteria
                            .iter()
                            .find(|c| c.id == result.criterion_id)
                            .map(|c| c.id.to_string())
                            .unwrap_or_else(|| result.criterion_id.clone());
                        Row::new(vec![
                            criterion,
                            status_label(&result.status).to_string(),
                            result.title.clone(),
                        ])
                    })
                    .collect();

                let widths = [
                    Constraint::Length(6),
                    Constraint::Length(8),
                    Constraint::Fill(1),
                ];
                let table = Table::new(rows, widths)
                    .header(
                        Row::new(vec!["ID", "Status", "Topic"])
                            .style(ratatui::style::Style::default().fg(Color::White).bold()),
                    )
                    .block(
                        Block::default()
                            .borders(Borders::ALL)
                            .title("Criteria (↑/↓: select, ENTER: detail, q: back)")
                            .style(ratatui::style::Style::default()),
                    )
                    .row_highlight_style(ratatui::style::Style::default().fg(Color::Yellow).bold())
                    .highlight_symbol("▶ ");
                // Stateful so the row the user is about to drill into is the
                // row they can see highlighted.
                frame.render_stateful_widget(table, chunks[1], table_state);
            } else if !audit.domain_observations.is_empty() {
                let rows: Vec<Row> = audit
                    .domain_observations
                    .iter()
                    .map(|observation| {
                        Row::new(vec![
                            audit_domain_title(observation.domain).to_owned(),
                            observation_state_label(observation.state).to_owned(),
                            observation.source.clone(),
                            observation.subject_url.clone(),
                        ])
                    })
                    .collect();
                let table = Table::new(
                    rows,
                    [
                        Constraint::Length(18),
                        Constraint::Length(14),
                        Constraint::Length(30),
                        Constraint::Fill(1),
                    ],
                )
                .header(
                    Row::new(vec!["Domaine", "État", "Source", "URL"])
                        .style(ratatui::style::Style::default().fg(Color::White).bold()),
                )
                .block(
                    Block::default()
                        .borders(Borders::ALL)
                        .title("Domain observations"),
                );
                frame.render_stateful_widget(table, chunks[1], &mut wizard.table_state);
            }
        }
        AuditStep::DrillDown {
            audit,
            criterion_id,
        } => {
            let criterion = rgaa_core::RgaaCriteria::all()
                .iter()
                .find(|c| c.id == *criterion_id)
                .cloned();

            let result = audit
                .pages
                .first()
                .and_then(|p| p.criteria.iter().find(|r| r.criterion_id == *criterion_id))
                .or_else(|| {
                    audit
                        .site_criteria
                        .iter()
                        .find(|r| r.criterion_id == *criterion_id)
                });

            let mut lines: Vec<Line> = vec![];

            if let Some(c) = &criterion {
                lines.push(Line::from(format!("Criterion {} — {}", c.id, c.title)));
                lines.push(Line::from(""));
            }
            if let Some(r) = result {
                lines.push(
                    Line::from(format!("Status: {}", status_label(&r.status)))
                        .fg(status_color(&r.status)),
                );
                if let Some(ref just) = r.justification {
                    lines.push(Line::from(format!("Justification: {}", just)));
                }
                if let Some(conf) = r.confidence {
                    lines.push(Line::from(format!("Confidence: {:.0}%", conf * 100.0)));
                }
                if !r.violations.is_empty() {
                    lines.push(Line::from(""));
                    lines.push(Line::from(format!("{} violation(s):", r.violations.len())));
                    for v in &r.violations {
                        lines.push(Line::from(format!(
                            "  - [{}] {} ({} node(s))",
                            v.impact, v.description, v.nodes_affected
                        )));
                    }
                }
            }

            frame.render_widget(
                Block::default()
                    .title("Criterion Detail")
                    .borders(Borders::ALL)
                    .border_style(Color::White),
                chunks[1],
            );
            let inner = Layout::default()
                .constraints([Constraint::Fill(1)])
                .split(chunks[1])[0];
            frame.render_widget(Paragraph::new(Text::from(lines)).scroll((0, 0)), inner);
            frame.render_widget(
                Paragraph::new("ESC: back")
                    .alignment(Alignment::Center)
                    .fg(Color::DarkGray),
                chunks[2],
            );
        }
        AuditStep::Error(msg) => {
            let lines = vec![
                Line::from("Audit failed:").fg(Color::Red),
                Line::from(""),
                Line::from(msg.as_str()),
            ];
            frame.render_widget(
                Block::default()
                    .title("Error")
                    .borders(Borders::ALL)
                    .border_style(Color::Red),
                chunks[1],
            );
            let inner = Layout::default()
                .constraints([Constraint::Fill(1)])
                .split(chunks[1])[0];
            frame.render_widget(Paragraph::new(Text::from(lines)), inner);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn audit_type_cycles_through_the_three_scopes() {
        use rgaa_core::AuditType::{Complementaire, Complet, Rapide};
        assert_eq!(next_audit_type(Rapide), Complementaire);
        assert_eq!(next_audit_type(Complementaire), Complet);
        assert_eq!(next_audit_type(Complet), Rapide);
        assert_eq!(AuditWizard::default().audit_type, Complet);
    }

    #[test]
    fn scope_lines_flag_partial_audits_only() {
        use rgaa_core::AuditType::{Complet, Rapide};
        let rapide = scope_lines(Rapide, 25);
        assert!(rapide[0].contains("25 critères"));
        assert!(rapide[1].contains("audit partiel"));
        assert_eq!(scope_lines(Complet, 106).len(), 1);
        // SEO-only run: no RGAA criterion evaluated, so no scope claim.
        assert!(scope_lines(Rapide, 0).is_empty());
    }

    #[test]
    fn domain_counts_fit_in_80_columns() {
        let observation = |domain, state| rgaa_core::DomainObservation {
            domain,
            subject_url: "https://a.test/".into(),
            source: "s".into(),
            state,
            detail: serde_json::Value::Null,
            observed_at: String::new(),
            complete: true,
            evidence_sha256: None,
        };
        let observations: Vec<_> = (0..1000)
            .flat_map(|_| {
                [
                    rgaa_core::DomainObservationState::Observed,
                    rgaa_core::DomainObservationState::Issue,
                    rgaa_core::DomainObservationState::NeedsReview,
                    rgaa_core::DomainObservationState::Unknown,
                ]
            })
            .flat_map(|state| {
                [
                    observation(rgaa_core::AuditDomain::Seo, state),
                    observation(rgaa_core::AuditDomain::AssistantsIa, state),
                ]
            })
            .collect();
        let lines = domain_count_lines(&observations);
        assert_eq!(lines.len(), 4);
        assert!(
            lines.iter().all(|line| line.chars().count() <= 80),
            "{lines:?}"
        );
        assert!(lines[1].contains("needs_review 1000 (non évalué)"));
        assert!(lines[1].contains("unknown 1000 (non évalué)"));
    }
}
