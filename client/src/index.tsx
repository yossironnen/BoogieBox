/**
 * Defines Index behavior for BoogieBox.
 */

import React from 'react'
import ReactDOM from 'react-dom/client'
import './base.css'
import './vintage.css'

const style = document.createElement('style')
style.textContent = `
  *, *::before, *::after { box-sizing: border-box; margin: 0; padding: 0; }
  html, body, #root { height: 100%; }
  body { -webkit-font-smoothing: antialiased; }
  ::-webkit-scrollbar { width: 6px; }
  ::-webkit-scrollbar-track { background: #09090b; }
  ::-webkit-scrollbar-thumb { background: #3f3f46; border-radius: 3px; }
  button:disabled { opacity: 0.4; cursor: not-allowed; }
`
document.head.appendChild(style)

class ErrorBoundary extends React.Component<{ children: React.ReactNode }, { error: Error | null }> {
  constructor(props: { children: React.ReactNode }) {
    super(props);
    this.state = { error: null };
  }
  static getDerivedStateFromError(error: Error) { return { error }; }
  render() {
    if (this.state.error) {
      return (
        <div style={{ padding: 32, fontFamily: 'monospace', background: '#09090b', color: '#ef4444', minHeight: '100vh' }}>
          <h2 style={{ marginBottom: 16 }}>React render error</h2>
          <pre style={{ whiteSpace: 'pre-wrap', wordBreak: 'break-all', fontSize: 15 }}>{this.state.error.message}{'\n\n'}{this.state.error.stack}</pre>
        </div>
      );
    }
    return this.props.children;
  }
}

/** Jukebox guests get a small page of their own; none of the signed-in app is loaded for them. */
const isGuestPage = /^\/jukebox\/?$/.test(window.location.pathname)
const page: Promise<{ default: React.ComponentType }> = isGuestPage ? import('./jukebox/GuestPage') : import('./App')

void page.then(({ default: Page }) => {
  ReactDOM.createRoot(document.getElementById('root')!).render(
    <ErrorBoundary>
      <Page />
    </ErrorBoundary>
  )
})
