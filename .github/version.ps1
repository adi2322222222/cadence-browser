# Tells the jobs of a release which version they build and where its updates are.
$ErrorActionPreference = "Stop"
$package = (cargo metadata --no-deps --format-version 1 | ConvertFrom-Json).packages | Where-Object name -eq hedgewren
$version = $package.version
$address = "https://github.com/$env:GITHUB_REPOSITORY/releases"
# Fresh block lists live in the `lists` release. .github/workflows/lists.yml updates them.
"HEDGEWREN_LISTS_ADDRESS=$address/download/lists" >> $env:GITHUB_ENV
if ($env:NAME -eq "Hedgewren Dev") {
  # Many builds of Hedgewren Dev have the same number in Cargo.toml.
  $version += "-dev.$env:GITHUB_RUN_NUMBER"
  "HEDGEWREN_DEV=1" >> $env:GITHUB_ENV
  "HEDGEWREN_VERSION=$version" >> $env:GITHUB_ENV
  # GitHub's "latest" is always Hedgewren, so the newest one of Dev has a fixed place.
  $address += "/download/hedgewren-dev"
} else {
  $address += "/latest/download"
}
"HEDGEWREN_UPDATE_ADDRESS=$address" >> $env:GITHUB_ENV
"version=$version" >> $env:GITHUB_OUTPUT
