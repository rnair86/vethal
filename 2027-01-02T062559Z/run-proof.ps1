$ErrorActionPreference = 'Stop'
Set-Location 'D:\Projects\Vethal\.worktrees\Vethal\issue-28-short-replies'
$out = Split-Path -Parent $MyInvocation.MyCommand.Path

function Invoke-Check {
    param([string]$Name, [scriptblock]$Command)
    $log = Join-Path $out "$Name.log"
    "Run at $(Get-Date).ToUniversalTime().ToString('yyyy-MM-ddTHH:mm:ssZ')" | Out-File -FilePath $log -Encoding utf8
    & $Command *>&1 | Out-File -FilePath $log -Append -Encoding utf8
    if ($LASTEXITCODE -ne 0) {
        Write-Host "FAIL $Name exit $LASTEXITCODE"
        exit 1
    }
    Write-Host "PASS $Name"
}

Invoke-Check 'context-git' {
    git rev-parse HEAD
    git status --short
    git log --oneline origin/main..HEAD
}
Invoke-Check 'ac1-short-reply-search' {
    cargo test -p vethal-core --offline search::tests::twelve_hits_return_short_reply_at_winning_tier -- --exact
}
Invoke-Check 'ac2-oversized-truncation' {
    cargo test -p vethal-core --offline oversized_first
}
Invoke-Check 'ac3-freshness-search' {
    cargo test -p vethal-core --offline search::tests::mixed_freshness_filters_deleted_stale_and_worktree_modified -- --exact
}
Invoke-Check 'ac3-freshness-sqlite' {
    cargo test -p vethal-sqlite --offline --test sqlite_short_reply short_reply_search_and_outline_use_sqlite_results_with_freshness -- --exact
}
Invoke-Check 'ac4-word-search' {
    cargo test -p vethal-core --offline word_search
}
Invoke-Check 'ac4-word-search-sqlite' {
    cargo test -p vethal-sqlite --offline --test sqlite_short_reply word_search_fallback_returns_sqlite_matches_when_no_name_matches -- --exact
}
Invoke-Check 'ac5-outline' {
    cargo test -p vethal-core --offline outline::tests
}
Invoke-Check 'edge-search-cases' {
    cargo test -p vethal-core --offline search::tests::
}
Invoke-Check 'core-independence' {
    Get-Content crates/vethal-core/Cargo.toml
    cargo tree --offline -p vethal-core --depth 1
}
Invoke-Check 'check-fmt' {
    cargo fmt --check
}
Invoke-Check 'check-clippy' {
    cargo clippy --offline --all-targets -- -D warnings
}
Invoke-Check 'check-full-tests' {
    cargo test --offline
}

