# Polish Steps that fall into the end of P4
- Clean up the generated reports:
  - Items that exist in combined and single headers:
    - "Aircraft DB flags: none" - Remove this, and instead only display the marker next to the hex ID, if such a marker is present.
    - The ADS-B Hex identifier - this should go on the second row, not the top
    - If data is missing for privacy reasons - such as the aircraft owner - simply omit it.
    - What I envision that header looking like: (using N3731T as example, and '-' to represent the dot separator currently used)

    [SINGLE]
    N3731T - B738 BOEING 737-800
    HEX ID: a4417d [- Aircraft DB Marker ] - Owner: DELTA AIR LINES INC
    Timeframe: 2026-12-08 11:00 EST - 15:00 EST (2026-12-08 16:00 - 20:00 UTC)
    ADS-B track log - generated 2026-12-12 01:00 EST

    [COMBINED][SUMMARY]
    N3731T - B738 BOEING 737-800
    HEX ID: a4417d - Owner: DELTA AIR LINES INC
    Combined ADS-B track log - 3 flights - generated 2026-12-12 01:00 EST

    [COMBINED][INDIVIDUAL]
    N3731T - B738 BOEING 737-800
    HEX ID: a4417d - Owner: DELTA AIR LINES INC
    Timeframe: 2026-12-08 11:00 EST - 15:00 EST (2026-12-08 16:00 - 20:00 UTC)
    ADS-B track log - flight 1 of 3 - generated 2026-12-12 01:00 EST

    - NOTE:
      - The timeframe is still left out of the combined summary since the table below it captures the timeframes

  - Flight summary table on combined reports:
    - Instead of "Flight" set "Timeframe" as the column header for time windows
    - Trim the warnings to be more meaningful. For example, instead of "the window starts while the aircraft is airborne, so it probably clips a flight," have it say "timeframe may exclude the start of a flight". Likewise for the version of that warning when the window ends, "timeframe may exclude the end of a flight."
    - Leave out the "Positions are the first and last in each flight." That much is obvious by the column headers "First position" and "Last position."
    - Rephrase "Airborne time is observed time: gaps of over 10 minutes are left out" as "Airborne time counts only time covered by data; stretches of more than 10 minutes without data are not counted."
    - Omit "Altitudes are barometric"
    - Omit the "Each flight's page lists its data sources iwth SHA-256 hashes." The reader will see them when they read on.
  - Individual pages of combined reports:
    - Remove the "flight 1 of 3" at the bottom of the page, where it is currently after "alg 0.1.0", since now it is included in the header for that page (see notes above)
  - Single reports and individual pages of combined reports:
    - Map header:
      - Rephrase the warnings, just like they were rephrased for the flight summary table (see notes above)
      - The airborne time and max altitude are redundant with the table on the right side of the header. Leave only the warnings, number of points, and number of legs.
    - Altitude and speed plot:
      - Although it takes more horizontal space, list out the thousands in the altitude axis numbering (e.g. 1,000, 3,000, 30,000, 40,000)
      - remove the "(colour = time, as on the map)", I think it speaks for itself when the reader looks at the timescale just under the map.
      - plot ground speed in green instead of black
    - Both map and altitude/speed plots:
      - Strip empty time from the plotted timeframe. Still list the original timeframe in the header as it is currently, but then trim the plots so that the start time is at the first point and the end time is at the last point. This means that the plots are scoped to the relevant data. This means no change in presentation of timeframes that clip flights at both ends.
- GUI: Add a CSV import function
  - Read time windows from a CSV file. The format is simple: Six columns, three for start date, time, and timezone, and three for end date, time, and timezone.
  - If a timeframe is too recent, simply show a "may not be published yet" warning, and understandably no report would be generated from it.
  - The CSV should not have to populate the tail number. That's easy enough for someone to type in.
  - In the GUI, importing a CSV should auto-populate additional rows. TBD whether this should work via the CLI; if it's useful for regression testing then I'd say implement it in the CLI, too.
