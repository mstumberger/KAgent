import { StrictMode } from 'react'
import { createRoot } from 'react-dom/client'
import '@fontsource-variable/sora'
import '@fontsource-variable/nunito'
import '@fontsource-variable/jetbrains-mono'
import './index.css'
import App from './App.tsx'
import { watchForNewBuild } from './freshness'
import { evaluate, installIdle, setKeepAwake } from './idle'
import { voice } from './voice/controller'

// A hidden page stops its timers and its animations (idle.ts); a voice session keeps it awake.
setKeepAwake(() => voice.active || (voice.status !== 'idle' && voice.status !== 'error'))
installIdle()
voice.subscribe(() => evaluate())
watchForNewBuild()

createRoot(document.getElementById('root')!).render(
  <StrictMode>
    <App />
  </StrictMode>,
)
