import { version } from '../../../package.json';
import { inflateOptions, initializeEditor, loadOptions } from './functionality';
import { advancedOptions } from './xterm_advanced_options';
import { colorThemeOptions, configureColorThemeOptions } from './xterm_color_theme';
import { defaultOptions } from './xterm_defaults';
import { generalOptions } from './xterm_general_options';

function requireElement(id: string): HTMLElement {
  const group = document.getElementById(id);
  if (group == null) throw new Error(`Missing editor element: ${id}`);
  return group;
}

requireElement('version').textContent = version;
inflateOptions(generalOptions, requireElement('general_options'));
inflateOptions(colorThemeOptions, requireElement('color_theme'));
configureColorThemeOptions();
inflateOptions(advancedOptions, requireElement('advanced_options'));
loadOptions(defaultOptions);
initializeEditor();
