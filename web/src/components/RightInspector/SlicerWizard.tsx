import React from 'react';

/** The slicer hooks are disabled, so this panel must not hand out a command that looks like it works. */
export const SlicerWizard: React.FC = () => (
  <div className="slicer-wizard-root" style={{ display: 'flex', flexDirection: 'column', gap: '12px' }}>
    <div className="optimizer-card">
      <div className="opt-card-title">Slicer Hooks Unavailable</div>
      <div style={{ fontSize: '11px', color: 'var(--fg)', lineHeight: '1.6' }}>
        <p>The slicer post-processing hooks and the Cura script are disabled: they do not optimize or verify G-code.</p>
        <p>To check an exported file, run the command line tool with your machine's limits:</p>
        <code style={{ fontSize: '10.5px', color: 'var(--accent)', fontFamily: 'ui-monospace, monospace' }}>
          dry review-gcode part.gcode --bounds 0,250,0,210,0,220
        </code>
      </div>
    </div>
  </div>
);
