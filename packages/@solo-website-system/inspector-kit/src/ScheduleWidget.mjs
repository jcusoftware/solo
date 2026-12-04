// Generic 7-day weekly schedule editor table (#76).
import { h } from 'preact';
import { sanitizeIdSegment } from './helpers.mjs';

const DEFAULT_DAYS = ['monday', 'tuesday', 'wednesday', 'thursday', 'friday', 'saturday', 'sunday'];

function cap(word) {
  return word ? word[0].toUpperCase() + word.slice(1) : '';
}

export function ScheduleWidget({
  idPrefix = 'schedule',
  value = {},
  onChange,
  days = DEFAULT_DAYS,
}) {
  const current = value && typeof value === 'object' ? value : {};
  const orderedDays = days.filter((d) => Object.prototype.hasOwnProperty.call(current, d));
  const displayDays = orderedDays.length > 0 ? orderedDays : days;

  function updateDay(day, patch) {
    const existing = current[day] && typeof current[day] === 'object' ? current[day] : {};
    const nextDay = { ...existing, ...patch };
    if (nextDay.closed) {
      delete nextDay.opens;
      delete nextDay.closes;
    } else {
      nextDay.closed = false;
      nextDay.opens = nextDay.opens || '09:00';
      nextDay.closes = nextDay.closes || '17:00';
    }
    onChange({
      ...current,
      [day]: nextDay,
    });
  }

  return h(
    'table',
    { class: 'sws-schedule-table' },
    h(
      'thead',
      null,
      h(
        'tr',
        null,
        h('th', { scope: 'col' }, 'Day'),
        h('th', { scope: 'col' }, 'Closed'),
        h('th', { scope: 'col' }, 'Opens'),
        h('th', { scope: 'col' }, 'Closes'),
      ),
    ),
    h(
      'tbody',
      null,
      displayDays.map((day) => {
        const entry = current[day] && typeof current[day] === 'object' ? current[day] : { closed: true };
        const closed = Boolean(entry.closed);
        const dayId = `${sanitizeIdSegment(idPrefix)}-${sanitizeIdSegment(day)}`;
        const dayLabel = cap(day);

        return h(
          'tr',
          { key: day },
          h('th', { scope: 'row' }, dayLabel),
          h(
            'td',
            null,
            h('input', {
              id: `${dayId}-closed`,
              type: 'checkbox',
              checked: closed,
              'aria-label': `${dayLabel} closed`,
              onChange: (e) => updateDay(day, { closed: Boolean(e.currentTarget.checked) }),
            }),
          ),
          h(
            'td',
            null,
            h('input', {
              id: `${dayId}-opens`,
              type: 'text',
              class: 'sws-input sws-time-input',
              value: closed ? '' : entry.opens || '',
              disabled: closed,
              placeholder: '09:00',
              'aria-label': `${dayLabel} opens (HH:MM)`,
              onInput: (e) => updateDay(day, { closed: false, opens: e.currentTarget.value }),
            }),
          ),
          h(
            'td',
            null,
            h('input', {
              id: `${dayId}-closes`,
              type: 'text',
              class: 'sws-input sws-time-input',
              value: closed ? '' : entry.closes || '',
              disabled: closed,
              placeholder: '17:00',
              'aria-label': `${dayLabel} closes (HH:MM)`,
              onInput: (e) => updateDay(day, { closed: false, closes: e.currentTarget.value }),
            }),
          ),
        );
      }),
    ),
  );
}
