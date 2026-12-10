
$ErrorActionPreference = "Stop"

# Verify project root
if (-not (Test-Path ".\Cargo.toml")) {
    throw "Cargo.toml not found. Open PowerShell in the Always Spicy project root."
}

# Create .gitignore
$gitignore = @(
    "# Rust build artifacts"
    "/target/"
    ""
    "# Packaged releases and local verification captures"
    "/release/"
    "/verification/"
    "/repair-git.ps1"
    ""
    "# Debug symbols and generated files"
    "*.pdb"
    "*.ilk"
    "*.obj"
    "*.lib"
    "*.exp"
    ""
    "# Windows temporary files"
    "Thumbs.db"
    "Desktop.ini"
    "*.lnk"
    "*.tmp"
    ""
    "# Logs and local runtime data"
    "*.log"
    "/state.json"
    "/config.json"
    ""
    "# IDE files"
    ".idea/"
    ".vs/"
    ""
    "# Local environment and secrets"
    ".env"
    ".env.*"
    "!.env.example"
)

Set-Content -Path ".gitignore" -Value $gitignore -Encoding UTF8

# Initialize Git if necessary
git rev-parse --is-inside-work-tree *> $null

if ($LASTEXITCODE -ne 0) {
    git init
    if ($LASTEXITCODE -ne 0) {
        throw "Git initialization failed."
    }
}

# Configure GitHub remote
git remote get-url origin *> $null

if ($LASTEXITCODE -eq 0) {
    git remote set-url origin "https://github.com/lurkidev/alwayspicy.git"
} else {
    git remote add origin "https://github.com/lurkidev/alwayspicy.git"
}

if ($LASTEXITCODE -ne 0) {
    throw "Could not configure GitHub remote."
}

# Set publishing branch
git branch -M main

if ($LASTEXITCODE -ne 0) {
    throw "Could not rename branch to main."
}

# Stage source files
git add -A

if ($LASTEXITCODE -ne 0) {
    throw "Git staging failed."
}

# Validate staged changes
git diff --cached --check

if ($LASTEXITCODE -ne 0) {
    throw "Whitespace errors detected. Commit cancelled."
}

# Commit only when there are staged changes
git diff --cached --quiet

if ($LASTEXITCODE -eq 1) {
    git commit -m "Initial source code release"

    if ($LASTEXITCODE -ne 0) {
        throw "Commit failed."
    }
} elseif ($LASTEXITCODE -ne 0) {
    throw "Could not inspect staged changes."
}

# Upload to GitHub
git push -u origin main

if ($LASTEXITCODE -ne 0) {
    throw "Push failed. Check GitHub authentication and remote status."
}

Write-Host ""
Write-Host "Always Spicy successfully uploaded to GitHub!" -ForegroundColor Green
Write-Host "Repository: https://github.com/lurkidev/alwayspicy"
