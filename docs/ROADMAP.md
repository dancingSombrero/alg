# DEVELOPMENT ROADMAP


## General guidelines
- Development proceeds in phases, and on branches.
- Standard branching conventions: pull latest from main, create a feature branch, make commits, implement testing and await review, merge to main when ready.
- There can be multiple branches and merges into main within a phase, but no single branch should span the work across multiple phases without prior authorization and reasonable cause.

## Phases

### P1) App structure
Create basic code for the frontend and backend, building and cleaning, test harness, deployment, documentation, etc.
Procure/generate example data.

### P2) GUI Wireframe
Layout the GUI with dummy actions in the background. Data entry validation. Simulate progress bar and cache management. Empty report. Zip archive download contains sample data.

### P3) Dummy Report
Create the output track log report, use the sample data.

### P4) Data retrieval and caching
Download the data and cache it. Build out the cache management tooling and test it out.

### P5) Data filtering
Build the per-time-window data filtering logic and generate real track log reports and data archives.
