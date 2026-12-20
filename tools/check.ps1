<#
.SYNOPSIS
  Every check that must pass before a commit is pushed, run locally in a visible window.
  There is no hosted CI: GitHub Actions minutes are kept for other projects.
.EXAMPLE
  pwsh tools/check.ps1            # fmt, clippy, tests, comment budget
  pwsh tools/check.ps1 -Docker    # same, plus the Docker image build
#>
param([switch] $Docker)

$steps = @(
    'cargo fmt --check',
    'cargo clippy --all-targets -- -D warnings',
    'cargo test',
    'node --test tools/comment_budget.test.mjs',
    'node tools/comment_budget.mjs'
)
if ($Docker) { $steps += 'docker build -t wowchat-check . && docker rmi wowchat-check' }

& (Join-Path $PSScriptRoot 'run-visible.ps1') -Name check -Command ($steps -join ' && ') -Wait -Tail 15
exit $LASTEXITCODE
