import React from 'react'
import ReactDOM from 'react-dom/client'
import App from './App'
import './index.css'
import { applyPerfMode } from './utils/perfMode'

applyPerfMode()

const params = new URLSearchParams(window.location.search)
const showPhoneFrame =
  params.get('mobile') === '1' && params.get('frame') !== '1' && window.innerWidth > 520

ReactDOM.createRoot(document.getElementById('root')!).render(
  <React.StrictMode>
    {showPhoneFrame ? (
      <div className="min-h-dvh w-full bg-[#050608] flex flex-col items-center justify-center p-4 gap-2">
        <div className="text-[11px] font-mono text-[#8A8F98]">
          Mobile Preview · 390×844
        </div>
        <iframe
          title="Playora Mobile Preview"
          src="/?mobile=1&frame=1"
          className="w-[390px] h-[min(844px,calc(100dvh-3.5rem))] rounded-[36px] border border-white/15 bg-[#08090A] shadow-[0_24px_80px_rgba(0,0,0,0.8)]"
        />
      </div>
    ) : (
      <App />
    )}
  </React.StrictMode>,
)
