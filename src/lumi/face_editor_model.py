"""Qt-independent transactional Face editor and bounded undo history."""
from copy import deepcopy
import json

from lumi import faces
from lumi.face_design import expand
from lumi.face_assets import FaceError


class FaceEditorModel:
    HISTORY_ENTRIES = 50
    HISTORY_BYTES = 8 * 1024 * 1024

    def __init__(self, definition, options=None, face_id=None):
        self.source_id = face_id
        self._source_document = faces.validate(definition)
        self.document = faces.with_options(definition, options)
        self.document['schema_version'] = max(3, self.document['schema_version'])
        self.past, self.future = [], []

    def _commit(self, candidate):
        candidate = faces.validate(candidate)
        if len(json.dumps(candidate).encode()) > faces.MAX_BYTES:
            raise FaceError('Edited Face exceeds its manifest budget.')
        if candidate == self.document:
            return
        self.past.append(self.document)
        self.document = candidate
        self.future.clear()
        while self.past and (len(self.past) > self.HISTORY_ENTRIES or
                sum(len(json.dumps(item).encode()) for item in self.past) > self.HISTORY_BYTES):
            self.past.pop(0)

    def undo(self):
        if self.past:
            self.future.append(self.document)
            self.document = self.past.pop()

    def redo(self):
        if self.future:
            self.past.append(self.document)
            self.document = self.future.pop()

    @property
    def widgets(self):
        return self.document['layout']['widgets']

    def update(self, index, changes, remove=()):
        candidate = deepcopy(self.document)
        if 'backing_override' in changes:
            candidate['schema_version'] = max(7, candidate['schema_version'])
        widget = candidate['layout']['widgets'][index]
        for key in remove:
            widget.pop(key, None)
        widget.update(deepcopy(changes))
        self._commit(candidate)

    def move(self, index, x, y, grid=10):
        if type(grid) is not int or not 1 <= grid <= 40:
            raise FaceError('Snap spacing must be 1–40 pixels.')
        widget = self.widgets[index]
        field = 'offset' if widget['type'] == 'group' else ('pos' if widget['type'] in ('text', 'image') else 'rect')
        coords = list(widget.get(field, [0, 0]))
        coords[:2] = [round(x / grid) * grid, round(y / grid) * grid]
        self.update(index, {field: coords})

    def nudge(self, indices, dx, dy):
        if type(dx) is not int or type(dy) is not int:raise FaceError('Movement must use whole pixels.')
        indices = sorted(set(indices))
        if not indices:return
        if any(type(index) is not int or not 0 <= index < len(self.widgets) for index in indices):
            raise FaceError('Choose valid layers to move.')
        candidate = deepcopy(self.document)
        for index in indices:
            widget = candidate['layout']['widgets'][index]
            field = 'offset' if widget['type'] == 'group' else ('pos' if widget['type'] in ('text', 'image') else 'rect')
            coords = list(widget.get(field, [0, 0]))
            for axis, delta in enumerate((dx, dy)):
                value = coords[axis]
                if isinstance(value, str) and value.startswith('$variable.'):
                    value = candidate.get('variables', {}).get(value[len('$variable.'):])
                if type(value) is not int:raise FaceError('Resolve this layer position before moving it.')
                coords[axis] = value + delta
            widget[field] = coords
        self._commit(candidate)

    def add(self, kind):
        defaults = {
            'text': dict(type='text', text='Label', pos=[240, 240], size=30, color='$accent', plate=True),
            'bar': dict(type='bar', data='cpu.load', rect=[120, 300, 240, 18], fg='$accent', bg='#202030'),
            'plate': dict(type='plate', rect=[120, 200, 240, 80], color='#101020', alpha=255),
        }
        if kind not in defaults:
            raise FaceError('Choose a text, bar, or backing widget.')
        candidate = deepcopy(self.document)
        candidate['layout']['widgets'].append(defaults[kind])
        self._commit(candidate)

    def delete(self, indices):
        candidate = deepcopy(self.document)
        candidate['layout']['widgets'] = [w for i, w in enumerate(self.widgets) if i not in set(indices)]
        self._commit(candidate)

    def reorder(self, index, delta):
        target = index + delta
        if 0 <= target < len(self.widgets):
            candidate = deepcopy(self.document)
            widgets = candidate['layout']['widgets']
            widgets[index], widgets[target] = widgets[target], widgets[index]
            self._commit(candidate)
            return target
        return index

    def group(self, indices, name):
        indices = sorted(set(indices))
        if not indices or indices != list(range(indices[0], indices[-1] + 1)):
            raise FaceError('Select adjacent widgets to preserve their drawing order.')
        if any(self.widgets[i]['type'] == 'group' for i in indices):
            raise FaceError('Expand an existing group before grouping its widgets.')
        candidate = deepcopy(self.document)
        groups = candidate.setdefault('groups', {})
        if name in groups:
            raise FaceError('A reusable group already has that name.')
        groups[name] = [deepcopy(self.widgets[i]) for i in indices]
        candidate['layout']['widgets'][indices[0]:indices[-1] + 1] = [dict(type='group', group=name, offset=[0, 0])]
        self._commit(candidate)
        return indices[0]

    def insert_group(self, name):
        candidate = deepcopy(self.document)
        candidate['layout']['widgets'].append(dict(type='group', group=name, offset=[0, 0]))
        self._commit(candidate)

    def ungroup(self, index):
        widget = self.widgets[index]
        if widget['type'] != 'group':
            raise FaceError('Choose a group instance to expand.')
        candidate = deepcopy(self.document)
        sample = deepcopy(candidate)
        sample['layout']['widgets'] = [widget]
        candidate['layout']['widgets'][index:index + 1] = expand(sample)
        self._commit(candidate)

    def set_named(self, field, values):
        if field not in ('palette', 'variables'):
            raise FaceError('Unknown authoring map.')
        candidate = deepcopy(self.document)
        candidate[field] = deepcopy(values)
        self._commit(candidate)

    def set_layer_font(self, index, selector, style=None):
        from lumi import font_catalog
        candidate = deepcopy(self.document)
        widget = candidate['layout']['widgets'][index]
        if widget['type'] != 'text':
            raise FaceError('Choose a text layer to set its font.')
        if selector == 'face':
            widget.pop('font', None); widget.pop('font_style', None)
        else:
            if selector.startswith('builtin:'):
                name = font_catalog.attach(candidate, selector[8:])
            elif selector.startswith('asset:') and candidate.get('assets', {}).get(selector[6:], {}).get('kind') == 'font':
                name = selector[6:]
            else:
                raise FaceError('Choose a bundled or Face font.')
            widget['font'] = name
            chosen = font_catalog.style(selector, candidate) if style is None else style
            if chosen == 'file-default':
                widget.pop('font_style', None)
            else:
                widget['font_style'] = chosen
                candidate['schema_version'] = max(5, candidate['schema_version'])
        self._commit(candidate)

    def set_font(self, options):
        self._commit(faces.with_options(self.document, options))

    def set_time_format(self, value):
        self._commit(faces.with_options(self.document, {"time_format": value}))

    def set_interval(self, value):
        if value is None:
            candidate = deepcopy(self.document)
            candidate['defaults'].pop('update_interval', None)
            self._commit(candidate)
        else:
            self._commit(faces.with_options(self.document, {'update_interval': value}))

    def set_layer_background(self, index, plate, override=True):
        candidate = deepcopy(self.document)
        widget = candidate['layout']['widgets'][index]
        if widget['type'] != 'text':
            raise FaceError('Choose a text layer to customize its background.')
        candidate['schema_version'] = max(7, candidate['schema_version'])
        widget.update(plate=deepcopy(plate), backing_override=override)
        self._commit(candidate)

    def set_backgrounds(self, options):
        self._commit(faces.with_options(self.document, options))

    @property
    def can_overwrite(self):
        return (isinstance(self.source_id, str) and self.source_id.startswith('user:')
                and self.source_id[5:] == self._source_document['id'])

    def save(self, name):
        if not self.can_overwrite:
            return self.save_copy(name)
        candidate = deepcopy(self.document)
        candidate['name'] = name
        candidate = faces.validate(candidate)
        saved = faces.replace_user(self.source_id, candidate, self._source_document)
        self._source_document = deepcopy(candidate)
        self.document = candidate
        return saved

    def save_copy(self, name):
        candidate = deepcopy(self.document)
        candidate['name'] = name
        # Explicit copies never replace an existing Face.
        with faces._library_lock():
            prefix = candidate['id'][:30] + '-edit'
            number, slug = 2, prefix
            while (faces.USER_DIR / (slug + '.json')).exists():
                slug = f'{prefix}-{number}'
                number += 1
            candidate['id'] = slug
            candidate = faces.validate(candidate)
            faces.check_budget(candidate)
            if len(json.dumps(candidate).encode()) > faces.MAX_BYTES:
                raise FaceError('Edited Face exceeds its manifest budget.')
            return faces._save_import(candidate)
