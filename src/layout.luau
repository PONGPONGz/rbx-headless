-- A cache lives for one property read or one scene snapshot.
return function(headless, host)
	local V = Vector2.new
	local function isText(obj)
		return obj:IsA("TextLabel") or obj:IsA("TextButton") or obj:IsA("TextBox")
	end
	local function viewport()
		return headless.viewport or V(1280, 720)
	end
	local function inset()
		return headless.guiInset or V(0, 58)
	end
	local function fontOf(g)
		return g.Font.Name
	end

	local function label(g, s)
		local str = g.Text
		local placeholder = g:IsA("TextBox") and str == ""
		if placeholder then
			str = g.PlaceholderText
		end
		if g.RichText then
			str = str:gsub("<br%s*/>", "\n"):gsub("<[^>]->", "")
		end
		if g.MaxVisibleGraphemes >= 0 then
			str = str:sub(1, (utf8.offset(str, g.MaxVisibleGraphemes + 1) or (#str + 1)) - 1)
		end
		local ok, font = pcall(fontOf, g)
		local constraint = g:FindFirstChildOfClass("UITextSizeConstraint")
		local item = {
			value = str,
			font = if ok then font else tostring(g.FontFace),
			size = g.TextSize * s,
			scaled = g.TextScaled,
			wrap = g.TextWrapped or g.TextScaled,
			align_x = g.TextXAlignment.Name,
			align_y = g.TextYAlignment.Name,
			line = g.LineHeight,
			min = if constraint then constraint.MinTextSize else 1,
			max = if constraint then constraint.MaxTextSize else 100 * s,
		}

		return item, placeholder
	end
	local function px(u, n, s)
		return u.Scale * n + u.Offset * s
	end
	local function resolve(u, n, s)
		return V(px(u.X, n.X, s), px(u.Y, n.Y, s))
	end
	local function box(obj, pos, size, scale)
		local zoom = obj:FindFirstChildOfClass("UIScale")
		local factor = if zoom then math.max(zoom.Scale, 0) else 1
		scale *= factor
		size *= factor
		if isText(obj) and obj.AutomaticSize.Name ~= "None" then
			local auto = obj.AutomaticSize.Name
			local mw = if auto == "Y" then size.X else 4096
			local mh = if auto == "X" then size.Y else 4096
			local w, h = host.measure(label(obj, scale), mw, mh)
			size = V(
				if auto == "Y" then size.X else math.max(w, size.X),
				if auto == "X" then size.Y else math.max(h, size.Y)
			)
		end
		local ratio = obj:FindFirstChildOfClass("UIAspectRatioConstraint")
		if ratio and ratio.AspectRatio > 0 then
			local r = ratio.AspectRatio
			size = V(math.min(size.X, size.Y * r), math.min(size.Y, size.X / r))
		end
		local limits = obj:FindFirstChildOfClass("UISizeConstraint")
		if limits then
			size = size:Max(limits.MinSize * scale):Min(limits.MaxSize * scale)
		end
		return { pos = pos - size * obj.AnchorPoint, size = size, scale = scale }
	end
	local function children(parent, b, cache)
		local origin, n, s = b.pos, b.size, b.scale
		local pad = parent:FindFirstChildOfClass("UIPadding")
		if pad then
			local start = V(px(pad.PaddingLeft, n.X, s), px(pad.PaddingTop, n.Y, s))
			origin += start
			n -= start + V(px(pad.PaddingRight, n.X, s), px(pad.PaddingBottom, n.Y, s))
		end
		if parent:IsA("ScrollingFrame") then
			origin -= parent.CanvasPosition * s
		end
		local grid = parent:FindFirstChildOfClass("UIGridLayout")
		local list = grid or parent:FindFirstChildOfClass("UIListLayout")
		local order = {}
		for i, c in parent:GetChildren() do
			if c:IsA("GuiObject") then
				cache[c] = box(c, origin + resolve(c.Position, n, s), resolve(c.Size, n, s), s)
				if list and c.Visible then
					table.insert(order, { obj = c, index = i })
				end
			end
		end
		if #order == 0 then
			return
		end
		local byName = list.SortOrder.Name == "Name"
		table.sort(order, function(a, b)
			local x = if byName then a.obj.Name else a.obj.LayoutOrder
			local y = if byName then b.obj.Name else b.obj.LayoutOrder
			if x == y then
				return a.index < b.index
			end
			return x < y
		end)
		local horizontal = list.FillDirection.Name == "Horizontal"
		local function axes(v)
			return if horizontal then v else V(v.Y, v.X)
		end
		local space = axes(n)
		local align = axes(
			V(
				({ Left = 0, Center = 0.5, Right = 1 })[list.HorizontalAlignment.Name],
				({ Top = 0, Center = 0.5, Bottom = 1 })[list.VerticalAlignment.Name]
			)
		)
		if grid then
			local cell = axes(resolve(grid.CellSize, n, s))
			local gap = axes(resolve(grid.CellPadding, n, s))
			local step = cell + gap
			local count = math.max(1, math.floor((space.X + gap.X) / math.max(1, step.X)))
			count =
				math.min(count, #order, if grid.FillDirectionMaxCells > 0 then grid.FillDirectionMaxCells else #order)
			local rows = math.ceil(#order / count)
			cache[list] = { size = axes(step * V(count, rows) - gap) }
			local start = (space + gap - step * V(count, rows)) * align
			local corner = grid.StartCorner.Name
			for i, item in order do
				local col, row = (i - 1) % count, math.floor((i - 1) / count)
				if string.find(corner, if horizontal then "Right" else "Bottom") then
					col = count - 1 - col
				end
				if string.find(corner, if horizontal then "Bottom" else "Right") then
					row = rows - 1 - row
				end
				local child = cache[item.obj]
				child.pos = origin + axes(start + step * V(col, row))
				child.size = axes(cell)
			end
		else
			local gap = px(list.Padding, space.X, s)
			local cross = 0
			local total = gap * (#order - 1)
			for _, item in order do
				cross = math.max(cross, axes(cache[item.obj].size).Y)
				total += axes(cache[item.obj].size).X
			end
			cache[list] = { size = axes(V(total, cross)) }
			local cursor = (space.X - total) * align.X
			for _, item in order do
				local child = cache[item.obj]
				local size = axes(child.size)
				child.pos = origin + axes(V(cursor, (space.Y - size.Y) * align.Y))
				cursor += size.X + gap
			end
		end
	end
	local function layout(obj, cache)
		cache = cache or {}
		if cache[obj] then
			return cache[obj]
		end
		if obj:IsA("LayerCollector") then
			local view = viewport()
			if obj:IsA("SurfaceGui") then
				view = obj.CanvasSize
				local part = obj.Adornee or obj.Parent
				if obj.SizingMode.Name == "PixelsPerStud" and part and part:IsA("BasePart") then
					local n, face = part.Size, obj.Face.Name
					local extent = if face == "Top" or face == "Bottom"
						then V(n.X, n.Z)
						elseif face == "Left" or face == "Right" then V(n.Z, n.Y)
						else V(n.X, n.Y)
					view = extent * obj.PixelsPerStud
				end
				view = view:Max(Vector2.one)
			end
			local top = Vector2.zero
			if obj:IsA("ScreenGui") and obj.ScreenInsets.Name == "CoreUISafeInsets" then
				top = inset():Min(view)
			end
			local size = view - top
			if obj:IsA("ScreenGui") and obj.ScreenInsets.Name == "TopbarSafeInsets" then
				size = V(view.X, math.min(view.Y, inset().Y))
			end
			cache[obj] = { pos = top, size = size, scale = 1, viewport = view }
		elseif (obj:IsA("GuiObject") or obj:IsA("UIGridStyleLayout")) and obj.Parent then
			children(obj.Parent, layout(obj.Parent, cache), cache)
			cache[obj] = cache[obj] or { pos = Vector2.zero, size = Vector2.zero, scale = 1 }
		else
			cache[obj] = { pos = Vector2.zero, size = Vector2.zero, scale = 1 }
		end
		return cache[obj]
	end
	local function contains(entry, point)
		local clip = entry.clip
		if point.X < clip[1] or point.Y < clip[2] or point.X >= clip[3] or point.Y >= clip[4] then
			return false
		end
		local d = point - entry.center
		local c, s = math.cos(math.rad(entry.angle)), math.sin(math.rad(entry.angle))
		local half = entry.box.size * 0.5
		return math.abs(c * d.X + s * d.Y) <= half.X
			and math.abs(c * d.Y - s * d.X) <= half.Y
			and half.X > 0
			and half.Y > 0
	end

	local function sort(entries)
		table.sort(entries, function(a, b)
			if a.z == b.z then
				return a.index < b.index
			end
			return a.z < b.z
		end)
	end
	local function walk(root, visitEntry)
		local cache, canvases = {}, {}
		if root:IsA("SurfaceGui") then
			table.insert(canvases, { obj = root })
		else
			for i, g in root:GetDescendants() do
				if g:IsA("ScreenGui") and g.Enabled and g:FindFirstAncestorOfClass("PlayerGui") then
					table.insert(canvases, { obj = g, z = g.DisplayOrder, index = i })
				end
			end
		end
		sort(canvases)
		local function visit(parent, clip, angle, center, pivot, entries, global)
			local children = {}
			for i, g in parent:GetChildren() do
				if g:IsA("GuiObject") and g.Visible then
					table.insert(children, { obj = g, z = g.ZIndex, index = i })
				end
			end
			if not global then
				sort(children)
			end
			for _, entry in children do
				local g = entry.obj
				local b = layout(g, cache)
				local mid = b.pos + b.size * 0.5
				local d = mid - pivot
				local c, s = math.cos(math.rad(angle)), math.sin(math.rad(angle))
				entry.center = center + Vector2.new(c * d.X - s * d.Y, s * d.X + c * d.Y)
				entry.angle = angle + g.Rotation
				entry.box, entry.clip, entry.index = b, clip, #entries + 1
				table.insert(entries, entry)
				local bounds = clip
				local turn = entry.angle % 360
				if g.ClipsDescendants and (turn < 1e-4 or turn > 360 - 1e-4) then
					local half = b.size * 0.5
					local p, e = entry.center - half, entry.center + half
					bounds = {
						math.max(clip[1], p.X),
						math.max(clip[2], p.Y),
						math.min(clip[3], e.X),
						math.min(clip[4], e.Y),
					}
				end
				visit(g, bounds, entry.angle, entry.center, mid, entries, global)
			end
		end
		local viewport
		for _, canvas in canvases do
			local g = canvas.obj
			viewport = layout(g, cache).viewport
			local entries = {}
			local global = g.ZIndexBehavior.Name == "Global"
			visit(g, { 0, 0, viewport.X, viewport.Y }, 0, Vector2.zero, Vector2.zero, entries, global)
			if global then
				sort(entries)
			end
			for _, entry in entries do
				visitEntry(entry)
			end
		end
		return viewport
	end
	local function textBounds(obj)
		local b = layout(obj)
		return V(host.measure(label(obj, b.scale), b.size.X, b.size.Y))
	end
	return {
		box = layout,
		walk = walk,
		contains = contains,
		label = label,
		textBounds = textBounds,
		isText = isText,
		inset = inset,
		viewport = viewport,
	}
end
