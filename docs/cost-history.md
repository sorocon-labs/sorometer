# Publishing Cost History on GitHub Pages

Artifacts produced by `sorometer` expire after GitHub Actions' retention window. To track how each contract call's CPU instructions and estimated fee evolve across commits on `main`, append each run's JSON report to a `history.json` file on a `gh-pages` branch and render a static HTML page.

## How it works

1. Run `sorometer` on every push to `main` (writing `sorometer-report.json`).
2. Fetch `history.json` from the `gh-pages` branch (or start with `[]` on the first run).
3. Run `scripts/cost_history.py`:
   ```bash
   python3 scripts/cost_history.py \
     --report sorometer-report.json \
     --history site/history.json \
     --out-html site/index.html \
     --commit "$GITHUB_SHA" \
     --timestamp "$(date -u +"%Y-%m-%dT%H:%M:%SZ")"
   ```
4. Push `history.json` and `index.html` to `gh-pages`.

## Using this in your own repository

Copy `.github/workflows/cost-history.yml` and `scripts/cost_history.py`, point `working-directory` and `config` at your scenario, and enable GitHub Pages from the `gh-pages` branch under **Settings -> Pages**. The generated `index.html` uses inline SVGs with one line per call for CPU instructions and fee (stroops), requiring no build step or external CDN.
