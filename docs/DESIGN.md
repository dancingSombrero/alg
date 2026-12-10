# DESIGN OUTLINE

## High-level purpose
Allow a user to specify an aircraft tail number and individual or multiple time windows. Then for each time window:
- pull the relevant archive data from ADSB.lol's released historical data in github
- search for logs from that aircraft that fit within the specified time window
- generate a graphical display of the track log which can be printed


# Design considerations

## User Interaction

### Data Input
Users must specify an aircraft tail number and at least one time window. Time windows are expressed in dates and times, and the time zone for each bound of the window must be specified.
Since ADS-B data is (likely) stored in Zulu, the window bounds will likely have to be converted, and it is very possible the window spreads across two days.
The user should be able to enter the time windows row-by-row, with an overall left-to-right workflow.

Example UI layout, preamble:
  (In drawing the UI, to preserve space, refer to the following legend      )
  (  $TC  = Trash-can, deletes selected row                                 )
  (  $DD  = Drop-down, in this case, usually to select a time zone          )
  (  $DTS = Date + Time selector                                            )
  (  $PI  = Page Icon, leads to drop-down to select PDF, or HTML            )
  (  $AI  = Archive Icon, leads to drop-down to select archive option       )

Example UI Layout:
+--------------------------------------------------------------------------------+
| ALG                                                                            |
| ADS-B Log Generator                                                            |
| _Generate presentable flight track logs_                                       |
+--------------------------------------------------------------------------------+
|  Tail Number: [ entry ]                             [GENERATE]                 |
+--------------------------------------------------------------------------------+
| Time Windows                                                           $PI $AI |
| $TC $DTS [Timezone $DD] --> $DTS [Timezone $DD] [    Progress Bar    ] $PI $AI |
| $TC $DTS [Timezone $DD] --> $DTS [Timezone $DD] [    Progress Bar    ] $PI $AI |
| +                                                                              |
+--------------------------------------------------------------------------------+
| Data sources:  abcdefghijklmnopqrstuvwxyz bla bla bla                          |
|   abcdefghijklmnopqrstuvwxyz bla bla bla                                       |
|   More generic footer info                                                     |
+--------------------------------------------------------------------------------+

Behavior:
- "Generate" button is greyed out until the user specifies a tail number and at least one time window
- Progress bar, Page Icon, and Archive Icon are greyed out until the user clicks "Generate."
- Page Icon and Archive icon remain greyed out if the data could not be found.
- Page Icon and Archive icon illuminate if the data could be retrieved, whether there were warnings or not.
- Repeated presses of "Generate" will take no further actions on successfully completed entries.
- Adding rows after having pressed "Generate" is OK, and pressing "Generate" again thereafter will pull data and generate track logs for only the new time windows.
- Top Page Icon and Archive Icon buttons will generate combined track logs and archives, respectively, for all time windows for which the generate action was successful.

### Progress
The user should know the progress of the search for matching data, whether the data is unavailable (no data for tail number in the specified window), whether the data is incomplete (e.g. continuous data just outside the window hints that the specified window is too short; or excessively large gaps during the window are flagged as potentially being unrelated flights), and when the data collection is complete.
What shoes is a progress bar. 
- Bar is grey while filling up
- Full bar in green means no problems retrieving the data
- Full bar in red means no data available for that time period
- Full bar in amber means the data is incomplete or otherwise has a problem.
The user can hover their mouse over the progress bar to reveal a tooltip-style popup with details (success, fail, or warnings as described above).


### Data Output
The user should be able to press the "Paper" icon to generate the presentable output.
The output should be a one-page document that looks something like this:

+--------------------------------------------------------------------------------+
| <TAIL_NO>                                                                      |
| <START DATE + TIME + ZONE> - <END DATE + TIME + ZONE>                          |
| ADS-B Track log, generated 02/20/2026 20:59 EST                                |
+--------------------------------------------------------------------------------+
|                                                                                |
|                         Map view of track log                                  |
|                                                                                |
+--------------------------------------------------------------------------------+
|                                                                                |
|                        Altitude + Airspeed Profile                             |
|                                                                                |
+--------------------------------------------------------------------------------+
| Data sources                                                                   |
|  <Links to associated release files used to generate this track log>           |
| Relevant dataset can be furnished upon request.                                |
+--------------------------------------------------------------------------------+

As for the archive output, it should contain the filtered data used to create the track log, in the selected archive format.

## Code

### Language and architecture
TBD. Open to Rust to run as desktop application, or to node.js/React/Typescript/ with Python or other backend, or other better options.

### Archival data retrieval
[ADSB.lol](https://adsb.lol) serves live and historical ADS-B data. The historical data is released in github repositories sorted by year, going back to 2020:
- https://github.com/adsblol/globe_history_2026
- https://github.com/adsblol/globe_history_2025
... etc.

The RELEASES.md in each repository has quick links to the production and staging package releases.
The README.md also contains generic instructions for how to concatenate and extract the data.
Pretty sure the data is formatted as JSON per this spec (see https://github.com/wiedehopf/readsb/blob/dev/README-json.md#trace-jsons), but have not confirmed.

An initial pass at the time windows should determine the required archives to download.

### Archival Data storage
These archives are massive, so as nice as it would be to cache them for quick retrieval later, this will quickly become unsustainable. Realistically, the application should allow the user to see how much cache storage is being used, available space, determine retention limits before deleting cached data (either size or time-based), and give the option to clear the cache or delete certain parts of the cache (based on historical time bounds, e.g. delete all cache files for the window 2021 - 2023).

Another option would be, instead of caching the data as json, save room by caching it in a binary format, or storing it in a database.
