// Reuse shipping TypeScript picker without Tauri/Android; build only this tiny CLI module.
import { build } from 'esbuild'
import { pathToFileURL } from 'node:url'
import { readFileSync, writeFileSync, mkdirSync } from 'node:fs'
import { resolve } from 'node:path'
const [file] = process.argv.slice(2)
if (!file) throw Error('usage: node scripts/rank-source-audit.mjs RUN.json')
mkdirSync('audit-results', { recursive: true })
const dest=resolve('audit-results/.rank-module.mjs')
await build({entryPoints:['src/redesign/smartPick.ts'],outfile:dest,format:'esm',platform:'node',bundle:true,logLevel:'silent'})
const {rankReleases,preferredLanguageLabel}=await import(pathToFileURL(dest).href+'?t='+Date.now())
const doc=JSON.parse(readFileSync(file,'utf8'))
for (const row of doc.titles) {
  const title=row.title
  for (const p of row.providers) {
    p.languages=[...new Set(p.releases.map(r=>preferredLanguageLabel(r,title.title)))].sort()
  }
  const releases=row.providers.flatMap(p=>p.releases)
  const picked=rankReleases(releases,{title:title.title,isEpisode:title.media_type!=='movie',runtimeMinutes:title.id==='series_episode'?81:null})[0]
  row.best=picked ? {
    provider:picked.release.provider,filename:picked.release.filename,
    language:preferredLanguageLabel(picked.release,title.title),quality:picked.release.quality,
    size_bytes:picked.release.size_bytes, torrent:picked.torrent,
    score:picked.score,play_class:picked.playClass,
    why:`${preferredLanguageLabel(picked.release,title.title)} tier; ${picked.torrent?'torrent':'direct'} class ${picked.playClass}; score ${picked.score}`
  }:null
}
writeFileSync(file,JSON.stringify(doc,null,2)+'\n')
console.log('ranked',file)
